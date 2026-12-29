use std::io::{self, IsTerminal};

use clap::CommandFactory;

use nobs_core::look::{
    depth, glyph, link, links_on, role_sgr, sgr, sgr_or_faint, state, utf8, Depth, Mark, Role,
    State, ACCENT, BOLD, BORDER, RESET,
};
use nobs_core::preflight::{Check, Status};
use nobs_tui::theme::{fitting, text_width};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Paint {
    pub depth: Depth,
    pub ascii: bool,
    pub width: usize,
    pub links: bool,
}

pub fn paint(
    terminal: bool,
    columns: Option<u16>,
    variable: impl Fn(&str) -> Option<String>,
) -> Option<Paint> {
    if !terminal {
        return None;
    }
    let depth = depth(
        variable("NO_COLOR").as_deref(),
        variable("COLORTERM").as_deref(),
        variable("TERM").as_deref(),
    );
    let ascii = !utf8(
        variable("LC_ALL").as_deref(),
        variable("LC_CTYPE").as_deref(),
        variable("LANG").as_deref(),
    );
    let width = columns
        .map(usize::from)
        .filter(|width| *width > 0)
        .or_else(|| {
            let width: usize = variable("COLUMNS")?.trim().parse().ok()?;
            (width > 0).then_some(width)
        })
        .unwrap_or(80);
    let links = links_on(
        terminal,
        variable("NO_COLOR").as_deref(),
        variable("TERM").as_deref(),
    );
    (depth != Depth::NoColor).then_some(Paint {
        depth,
        ascii,
        width,
        links,
    })
}

pub fn stdout_paint() -> Option<Paint> {
    let terminal = io::stdout().is_terminal();
    let columns = terminal
        .then(|| crossterm::terminal::size().ok())
        .flatten()
        .map(|(columns, _)| columns);
    paint(terminal, columns, |name| std::env::var(name).ok())
}

pub struct Frame<'a> {
    pub title: &'a [&'a str],
    pub header: bool,
    pub states: &'a [usize],
    pub links: &'a [usize],
    pub closing: Option<String>,
}

const NARROWED_FIRST_TO: usize = 20;

pub fn table<const N: usize>(paint: Option<Paint>, frame: Frame, lines: &[[String; N]]) -> String {
    table_narrowing(paint, frame, lines, None)
}

pub fn table_narrowing<const N: usize>(
    paint: Option<Paint>,
    frame: Frame,
    lines: &[[String; N]],
    first: Option<usize>,
) -> String {
    let Some(paint) = paint else {
        return crate::pad_lines(lines);
    };
    let rows = lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let header = frame.header && index == 0;
            line.iter()
                .enumerate()
                .map(|(column, text)| match header {
                    false if frame.states.contains(&column) => marked(paint, text),
                    false if frame.links.contains(&column) => Cell {
                        text: text.to_string(),
                        start: sgr(&ACCENT, paint.depth),
                    },
                    _ => Cell::plain(text),
                })
                .collect()
        })
        .collect();
    boxed(paint, &frame, rows, first)
}

pub fn checks(
    paint: Option<Paint>,
    title: &[&str],
    checks: &[Check],
    closing: Option<String>,
) -> String {
    let Some(paint) = paint else {
        return crate::check_lines(checks).join("\n");
    };
    let rows = checks
        .iter()
        .map(|check| {
            let (mark, role) = match check.status {
                Status::Ok => (Mark::Tick, Role::Good),
                Status::Warn => (Mark::Dot, Role::Warning),
                Status::Fail => (Mark::Cross, Role::Bad),
            };
            vec![
                Cell {
                    text: glyph(mark, paint.ascii).to_string(),
                    start: role_sgr(role, paint.depth),
                },
                Cell::plain(&check.name),
                Cell::plain(&check.detail),
            ]
        })
        .collect();
    let frame = Frame {
        title,
        header: false,
        states: &[0],
        links: &[],
        closing,
    };
    boxed(paint, &frame, rows, None)
}

struct Cell {
    text: String,
    start: String,
}

impl Cell {
    fn plain(text: &str) -> Cell {
        Cell {
            text: text.to_string(),
            start: String::new(),
        }
    }

    fn width(&self) -> usize {
        text_width(&self.text)
    }
}

fn marked(paint: Paint, text: &str) -> Cell {
    let word = text.split(" (").next().unwrap_or(text);
    let State { mark, role } = state(word);
    Cell {
        text: format!("{} {text}", glyph(mark, paint.ascii)),
        start: role_sgr(role, paint.depth),
    }
}

fn cut(text: &str, width: usize, ellipsis: &str) -> String {
    if text_width(text) <= width {
        return text.to_string();
    }
    format!("{}{ellipsis}", fitting(text, width.saturating_sub(1)))
}

fn fold(text: &str, width: usize, ellipsis: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        let word = cut(word, width, ellipsis);
        match lines.last_mut() {
            Some(line) if text_width(line) + 1 + text_width(&word) <= width => {
                line.push(' ');
                line.push_str(&word);
            }
            _ => lines.push(word),
        }
    }
    lines
}

fn painted(start: &str, text: &str) -> String {
    if start.is_empty() || text.is_empty() {
        text.to_string()
    } else {
        format!("{start}{text}{RESET}")
    }
}

fn boxed(paint: Paint, frame: &Frame, rows: Vec<Vec<Cell>>, first: Option<usize>) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(Cell::width)
                .max()
                .unwrap_or(0)
        })
        .collect();
    let room = paint.width.saturating_sub(4);
    let gaps = 2 * columns.saturating_sub(1);
    while widths.iter().sum::<usize>() + gaps > room {
        let widest = (0..columns)
            .filter(|column| !frame.states.contains(column) && widths[*column] > 1)
            .max_by_key(|column| widths[*column]);
        let Some(narrowed) = first
            .filter(|column| widths[*column] > NARROWED_FIRST_TO)
            .or(widest)
        else {
            break;
        };
        widths[narrowed] -= 1;
    }
    let ellipsis = if paint.ascii { "~" } else { "…" };
    let title = cut(
        &frame.title.join(if paint.ascii { " - " } else { " · " }),
        room.saturating_sub(2),
        ellipsis,
    );
    let content = widths.iter().sum::<usize>() + gaps;
    let inner = content.max(text_width(&title) + 2);
    let (corners, across, side) = match paint.ascii {
        false => (["╭", "╮", "╰", "╯"], "─", "│"),
        true => (["+", "+", "+", "+"], "-", "|"),
    };
    let border = sgr_or_faint(&BORDER, paint.depth);
    let edge = |text: String| painted(&border, &text);
    let header_start = format!("{BOLD}{}", role_sgr(Role::Dim, paint.depth));
    let mut out = vec![format!(
        "{}{}{}",
        edge(format!("{}{across} ", corners[0])),
        painted(BOLD, &title),
        edge(format!(
            " {}{}",
            across.repeat(inner - text_width(&title) - 1),
            corners[1]
        )),
    )];
    for (index, row) in rows.iter().enumerate() {
        let folded: Vec<Vec<String>> = row
            .iter()
            .enumerate()
            .map(|(column, cell)| fold(&cell.text, widths[column], ellipsis))
            .collect();
        let height = folded.iter().map(Vec::len).max().unwrap_or(1);
        for part in 0..height {
            let mut used = 0;
            let mut line = String::new();
            for (column, cell) in row.iter().enumerate() {
                if column > 0 {
                    line.push_str("  ");
                    used += 2;
                }
                let header = frame.header && index == 0;
                let start = match header {
                    true => header_start.as_str(),
                    false => cell.start.as_str(),
                };
                let text = folded[column].get(part).map_or("", String::as_str);
                let linked = paint.links && !text.is_empty() && frame.links.contains(&column);
                let shown = match (header, linked) {
                    (true, _) => painted(start, &text.to_uppercase()),
                    (false, true) => painted(start, &link(&cell.text, text)),
                    (false, false) => painted(start, text),
                };
                line.push_str(&shown);
                line.push_str(&" ".repeat(widths[column] - text_width(text)));
                used += widths[column];
            }
            line.push_str(&" ".repeat(inner - used));
            out.push(format!(
                "{} {line} {}",
                edge(side.to_string()),
                edge(side.to_string())
            ));
        }
    }
    out.push(edge(format!(
        "{}{}{}",
        corners[2],
        across.repeat(inner + 2),
        corners[3]
    )));
    if let Some(closing) = &frame.closing {
        out.push(hinted(paint, closing));
    }
    out.join("\n")
}

fn hinted(paint: Paint, closing: &str) -> String {
    let words: Vec<&str> = closing.split(' ').collect();
    let Some(first) = words.iter().position(|word| *word == "nobs") else {
        return closing.to_string();
    };
    let mut command = crate::Cli::command();
    let mut end = first + 1;
    while let Some(sub) = words
        .get(end)
        .and_then(|word| command.find_subcommand(word))
        .cloned()
    {
        command = sub;
        end += 1;
    }
    let key = format!("{BOLD}{}", sgr(&ACCENT, paint.depth));
    [
        &words[..first],
        &[painted(&key, &words[first..end].join(" ")).as_str()],
        &words[end..],
    ]
    .concat()
    .join(" ")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use nobs_core::alertmanager::{Alert, Silence};
    use nobs_core::locate::Found;
    use nobs_core::sonda::ScenarioRow;
    use nobs_core::sot::Device;
    use nobs_core::status::{Probe, Service, State as Probed, Target};

    use super::*;

    const COLOUR: Option<Paint> = at(200);

    const fn at(width: usize) -> Option<Paint> {
        Some(Paint {
            depth: Depth::Ansi16,
            ascii: false,
            width,
            links: true,
        })
    }

    fn fits(styled: &str, width: usize) -> String {
        let out = plain(styled);
        let wider: Vec<&str> = out
            .lines()
            .filter(|line| line.starts_with(['╭', '│', '╰', '+', '|']))
            .filter(|line| text_width(line) > width)
            .collect();
        assert!(wider.is_empty(), "{out}");
        out
    }

    fn plain(styled: &str) -> String {
        let mut out = String::new();
        let mut chars = styled.chars();
        while let Some(char) = chars.next() {
            if char == '\x1b' && chars.clone().next() == Some(']') {
                chars.by_ref().find(|char| *char == '\x1b');
                chars.next();
            } else if char == '\x1b' {
                chars.by_ref().find(|char| *char == 'm');
            } else {
                out.push(char);
            }
        }
        let widths: Vec<usize> = out
            .lines()
            .filter(|line| line.starts_with(['╭', '│', '╰', '+', '|']))
            .map(text_width)
            .collect();
        assert!(widths.windows(2).all(|pair| pair[0] == pair[1]), "{out}");
        out
    }

    fn variables<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    }

    const UTF8: (&str, &str) = ("LANG", "en_US.UTF-8");

    #[test]
    fn a_terminal_without_no_color_is_painted_at_the_depth_of_the_screen() {
        let env = [UTF8, ("COLORTERM", "truecolor")];
        assert_eq!(
            paint(true, None, variables(&env)),
            Some(Paint {
                depth: Depth::TrueColor,
                ascii: false,
                width: 80,
                links: true
            })
        );
        assert_eq!(
            paint(true, None, variables(&[UTF8, ("TERM", "xterm-256color")])),
            Some(Paint {
                depth: Depth::Ansi256,
                ascii: false,
                width: 80,
                links: true
            })
        );
    }

    #[test]
    fn a_pipe_is_never_painted() {
        assert_eq!(
            paint(
                false,
                Some(100),
                variables(&[UTF8, ("COLORTERM", "truecolor")])
            ),
            None
        );
    }

    #[test]
    fn a_set_no_color_is_not_painted_and_an_empty_one_is() {
        assert_eq!(
            paint(true, None, variables(&[UTF8, ("NO_COLOR", "1")])),
            None
        );
        assert_eq!(
            paint(true, None, variables(&[UTF8, ("NO_COLOR", "")])),
            at(80)
        );
    }

    #[test]
    fn a_locale_that_is_not_utf8_is_painted_in_ascii() {
        assert_eq!(
            paint(true, None, variables(&[("LANG", "C")])),
            Some(Paint {
                depth: Depth::Ansi16,
                ascii: true,
                width: 80,
                links: true
            })
        );
    }

    #[test]
    fn the_width_is_the_terminal_then_columns_then_80() {
        let columns = [UTF8, ("COLUMNS", "120")];
        let width = |terminal, env| paint(true, terminal, variables(env)).map(|paint| paint.width);
        assert_eq!(width(Some(100), &columns), Some(100));
        assert_eq!(width(None, &columns), Some(120));
        assert_eq!(width(Some(0), &columns), Some(120));
        assert_eq!(width(None, &[UTF8, ("COLUMNS", "wide")]), Some(80));
        assert_eq!(width(None, &[UTF8]), Some(80));
    }

    #[test]
    fn a_table_at_40_columns_folds_or_shortens_the_widest_cells_and_never_the_state() {
        let out = fits(&crate::status_table(&probes(), "packt", at(40)), 40);
        assert_eq!(
            out,
            [
                "╭─ packt · 3 services ─────────────────╮",
                "│ SERVICE  ADDRESS  STATE              │",
                "│ grafana  http:/…  ● ok               │",
                "│ logs     http:/…  ● down (no answer) │",
                "│ metrics  http:/…  ● ok               │",
                "╰──────────────────────────────────────╯",
                "1 of 3 services is not up yet. Run nobs status again in a few seconds.",
            ]
            .join("\n")
        );
    }

    #[test]
    fn a_narrow_ascii_box_shortens_with_a_tilde() {
        let ascii = Some(Paint {
            depth: Depth::Ansi16,
            ascii: true,
            width: 27,
            links: true,
        });
        let out = fits(&table(ascii, frame(&["lab"], None), &lines()), 27);
        assert!(out.is_ascii(), "{out}");
        assert!(out.contains("* down (no answer)"), "{out}");
        assert!(out.contains("gr~"), "{out}");
    }

    fn lines() -> Vec<[String; 2]> {
        [
            ["NAME", "STATE"],
            ["grafana", "ok"],
            ["loki", "down (no answer)"],
        ]
        .map(|row| row.map(String::from))
        .to_vec()
    }

    fn frame<'a>(title: &'a [&'a str], closing: Option<&str>) -> Frame<'a> {
        Frame {
            title,
            header: true,
            states: &[1],
            links: &[],
            closing: closing.map(String::from),
        }
    }

    #[test]
    fn a_linked_column_wraps_each_address_in_a_link_and_keeps_the_columns_aligned() {
        let lines = [
            ["NAME", "URL"],
            ["grafana", "http://localhost:3000"],
            ["loki", "http://l:3100"],
        ]
        .map(|row| row.map(String::from));
        let linked = Frame {
            links: &[1],
            states: &[],
            ..frame(&["t"], None)
        };
        let text = table(COLOUR, linked, &lines);

        assert!(
            text.contains("\x1b]8;;http://localhost:3000\x1b\\http://localhost:3000\x1b]8;;\x1b\\")
        );
        assert!(!text.contains("\x1b]8;;URL"));
        assert!(plain(&text).contains("│ loki     http://l:3100         │"));
        let unlinked = Frame {
            links: &[1],
            ..frame(&["t"], None)
        };
        assert_eq!(table(None, unlinked, &lines), crate::pad_lines(&lines));
    }

    #[test]
    fn a_dumb_terminal_is_painted_without_links() {
        let dumb = paint(true, None, variables(&[UTF8, ("TERM", "dumb")]));
        assert_eq!(dumb.map(|paint| paint.links), Some(false));
        let lines = [["NAME", "URL"], ["grafana", "http://localhost:3000"]]
            .map(|row| row.map(String::from));
        let linked = Frame {
            links: &[1],
            states: &[],
            ..frame(&["t"], None)
        };
        assert!(!table(dumb, linked, &lines).contains("\x1b]8;;"));
    }

    #[test]
    fn a_wide_character_keeps_the_box_border_in_place() {
        let lines = [
            ["NAME", "FOLDER"],
            ["🔥 alert", "日本語のフォルダ名前"],
            ["plain", "x"],
        ]
        .map(|row| row.map(String::from));
        let unmarked = Frame {
            states: &[],
            ..frame(&["実験室"], None)
        };
        let out = fits(&table(at(30), unmarked, &lines), 30);
        assert_eq!(
            out,
            [
                "╭─ 実験室 ───────────────────╮",
                "│ NAME      FOLDER           │",
                "│ 🔥 alert  日本語のフォル…  │",
                "│ plain     x                │",
                "╰────────────────────────────╯",
            ]
            .join("\n")
        );
    }

    #[test]
    fn without_paint_the_table_is_the_plain_padded_lines_byte_for_byte() {
        assert_eq!(
            table(None, frame(&["t"], Some("closing")), &lines()),
            crate::pad_lines(&lines())
        );
    }

    #[test]
    fn with_paint_the_table_is_a_rounded_box_with_marked_states_and_the_closing_line() {
        let out = table(
            COLOUR,
            frame(&["lab", "2 services"], Some("Run it again.")),
            &lines(),
        );
        assert_eq!(
            plain(&out),
            [
                "╭─ lab · 2 services ──────────╮",
                "│ NAME     STATE              │",
                "│ grafana  ● ok               │",
                "│ loki     ● down (no answer) │",
                "╰─────────────────────────────╯",
                "Run it again.",
            ]
            .join("\n")
        );
    }

    #[test]
    fn the_header_is_bold_and_a_state_cell_is_in_its_role_colour() {
        let out = table(COLOUR, frame(&["lab"], None), &lines());
        assert!(out.contains("\x1b[1m\x1b[2mNAME\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[1m\x1b[2mSTATE\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[32m● ok\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[31m● down (no answer)\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[1mlab\x1b[0m"), "{out:?}");
    }

    #[test]
    fn ascii_paint_draws_the_box_and_the_marks_in_ascii() {
        let ascii = Some(Paint {
            depth: Depth::Ansi16,
            ascii: true,
            width: 80,
            links: true,
        });
        let out = plain(&table(ascii, frame(&["lab", "2"], None), &lines()));
        assert!(out.is_ascii(), "{out}");
        assert_eq!(
            out,
            [
                "+- lab - 2 -------------------+",
                "| NAME     STATE              |",
                "| grafana  * ok               |",
                "| loki     * down (no answer) |",
                "+-----------------------------+",
            ]
            .join("\n")
        );
    }

    fn check(name: &str, status: Status, detail: &str) -> Check {
        Check {
            name: name.to_string(),
            status,
            detail: detail.to_string(),
        }
    }

    #[test]
    fn a_check_list_has_a_tick_a_warning_dot_or_a_cross_and_its_closing_line() {
        let list = [
            check("docker", Status::Ok, "Docker 29.8.2"),
            check("memory", Status::Warn, "7 GiB"),
            check("disk", Status::Fail, "4 GiB free"),
        ];
        let out = checks(
            COLOUR,
            &["this machine"],
            &list,
            Some("Fix disk.".to_string()),
        );
        assert_eq!(
            plain(&out),
            [
                "╭─ this machine ───────────╮",
                "│ ✓  docker  Docker 29.8.2 │",
                "│ ●  memory  7 GiB         │",
                "│ ✗  disk    4 GiB free    │",
                "╰──────────────────────────╯",
                "Fix disk.",
            ]
            .join("\n")
        );
        assert!(out.contains("\x1b[32m✓\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[33m●\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[31m✗\x1b[0m"), "{out:?}");
    }

    #[test]
    fn without_paint_a_check_list_is_the_plain_check_lines() {
        let list = [check("docker", Status::Ok, "Docker 29.8.2")];
        assert_eq!(
            checks(None, &["this machine"], &list, Some("x".to_string())),
            crate::check_lines(&list).join("\n")
        );
    }

    #[test]
    fn the_border_follows_the_depth() {
        let full = Some(Paint {
            depth: Depth::TrueColor,
            ascii: false,
            width: 80,
            links: true,
        });
        let out = table(full, frame(&["lab"], None), &lines());
        assert!(out.starts_with("\x1b[38;2;69;71;90m╭─ \x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[38;2;166;227;161m● ok\x1b[0m"), "{out:?}");
    }

    fn probe(service: Service, base: &str, state: Probed) -> Probe {
        Probe {
            target: Target {
                service,
                base: base.to_string(),
                path: "/",
            },
            state,
        }
    }

    fn probes() -> Vec<Probe> {
        vec![
            probe(Service::Grafana, "http://localhost:3000", Probed::Ok),
            probe(
                Service::Logs,
                "http://localhost:3001",
                Probed::Down("io: Connection refused (os error 61)".to_string()),
            ),
            probe(Service::Metrics, "http://localhost:9090", Probed::Ok),
        ]
    }

    #[test]
    fn status_and_addresses_print_an_address_without_its_login() {
        let login = "http://nobs-t-x:nobs-t-not-a-secret@nobs-t-host:3000";
        let probes = [probe(Service::Grafana, login, Probed::Ok)];
        let place = |_: &str| Some(login.to_string());
        for paint in [None, COLOUR] {
            for out in [
                crate::status_table(&probes, "packt", paint),
                crate::addresses_table(paint, &place),
            ] {
                assert!(out.contains("http://nobs-t-host:3000"), "{out}");
                assert!(!out.contains("nobs-t-x"), "{out}");
                assert!(!out.contains("nobs-t-not-a-secret"), "{out}");
            }
        }
    }

    #[test]
    fn status_with_a_service_down_is_a_box_named_after_the_environment_with_a_closing_line() {
        let out = crate::status_table(&probes(), "packt", COLOUR);
        assert_eq!(
            plain(&out),
            [
                "╭─ packt · 3 services ───────────────────────────────╮",
                "│ SERVICE  ADDRESS                STATE              │",
                "│ grafana  http://localhost:3000  ● ok               │",
                "│ logs     http://localhost:3001  ● down (no answer) │",
                "│ metrics  http://localhost:9090  ● ok               │",
                "╰────────────────────────────────────────────────────╯",
                "1 of 3 services is not up yet. Run nobs status again in a few seconds.",
            ]
            .join("\n")
        );
        assert!(out.contains("\x1b[31m● down (no answer)\x1b[0m"), "{out:?}");
    }

    #[test]
    fn status_draws_a_bold_dim_header_accent_linked_addresses_and_the_command_in_bold_accent() {
        let out = crate::status_table(&probes(), "packt", COLOUR);
        assert!(out.contains("\x1b[1m\x1b[2mADDRESS\x1b[0m"), "{out:?}");
        assert!(
            out.contains(
                "\x1b[36m\x1b]8;;http://localhost:3000\x1b\\http://localhost:3000\x1b]8;;\x1b\\\x1b[0m"
            ),
            "{out:?}"
        );
        assert!(
            out.ends_with(
                "\n1 of 3 services is not up yet. Run \x1b[1m\x1b[36mnobs status\x1b[0m again in a few seconds."
            ),
            "{out:?}"
        );
        let unlinked = Paint {
            links: false,
            depth: Depth::Ansi256,
            ..COLOUR.unwrap()
        };
        let out = crate::status_table(&probes(), "packt", Some(unlinked));
        assert!(
            out.contains("\x1b[38;5;111mhttp://localhost:9090\x1b[0m"),
            "{out:?}"
        );
        assert!(
            out.contains("Run \x1b[1m\x1b[38;5;111mnobs status\x1b[0m again"),
            "{out:?}"
        );
        let plain_table = crate::status_table(&probes(), "packt", None);
        assert!(!plain_table.contains('\x1b'), "{plain_table}");
    }

    #[test]
    fn a_closing_hint_marks_the_whole_command_and_only_the_command() {
        let list = [check("disk", Status::Fail, "4 GiB free")];
        let out = crate::checks_text(&list, "setup", COLOUR);
        assert!(
            out.ends_with("\nFix disk, then run \x1b[1m\x1b[36mnobs setup\x1b[0m again."),
            "{out:?}"
        );
        let unhinted = table(COLOUR, frame(&["t"], Some("Run it again.")), &lines());
        assert!(unhinted.ends_with("\nRun it again."), "{unhinted:?}");
    }

    #[test]
    fn status_says_no_answer_in_the_box_and_keeps_the_raw_cause_in_the_plain_table() {
        let refused = [
            probe(
                Service::Logs,
                "http://localhost:3001",
                Probed::Down("io: Connection refused (os error 61)".to_string()),
            ),
            probe(
                Service::Metrics,
                "http://localhost:9090",
                Probed::Down("timeout: global".to_string()),
            ),
            probe(
                Service::Alerts,
                "http://nowhere:9093",
                Probed::Down("host not found".to_string()),
            ),
            probe(
                Service::Sot,
                "http://localhost:8000",
                Probed::Down("io: Connection reset by peer (os error 54)".to_string()),
            ),
        ];
        let out = plain(&crate::status_table(&refused, "packt", COLOUR));
        let rows: Vec<&str> = out.lines().skip(2).take(4).collect();
        assert_eq!(
            rows,
            [
                "│ logs     http://localhost:3001  ● down (no answer)         │",
                "│ metrics  http://localhost:9090  ● down (no answer in time) │",
                "│ alerts   http://nowhere:9093    ● down (host not found)    │",
                "│ sot      http://localhost:8000  ● down (cannot reach)      │",
            ]
        );
        let plain_table = crate::status_table(&refused, "packt", None);
        assert!(
            plain_table.contains("down (io: Connection refused (os error 61))"),
            "{plain_table}"
        );
        assert!(!plain_table.contains("no answer"), "{plain_table}");
    }

    #[test]
    fn status_without_paint_is_the_plain_table_and_with_every_service_up_has_no_closing_line() {
        let plain_table = crate::status_table(&probes(), "packt", None);
        assert!(plain_table.starts_with("Service "), "{plain_table}");
        assert!(plain_table.contains(" URL "), "{plain_table}");
        assert!(plain_table.contains("logs (Loki)"), "{plain_table}");
        assert!(!plain_table.contains('│'), "{plain_table}");
        assert!(!plain_table.contains('\x1b'), "{plain_table}");
        let up = [probe(Service::Grafana, "http://localhost:3000", Probed::Ok)];
        let styled = crate::status_table(&up, "packt", COLOUR);
        assert!(styled
            .contains("\x1b]8;;http://localhost:3000\x1b\\http://localhost:3000\x1b]8;;\x1b\\"));
        let out = plain(&styled);
        assert!(out.ends_with('╯'), "{out}");
    }

    #[test]
    fn preflight_with_a_failed_check_names_what_to_fix_and_the_command_to_run_again() {
        let list = [
            check("docker", Status::Ok, "Docker version 29.8.2"),
            check("compose", Status::Ok, "Docker Compose version v2.40.0"),
            check("memory", Status::Ok, "16 GiB"),
            check("disk", Status::Fail, "4 GiB free"),
            check("network", Status::Warn, "no answer from github.com"),
        ];
        let out = crate::checks_text(&list, "setup", COLOUR);
        assert_eq!(
            plain(&out),
            [
                "╭─ this machine ─────────────────────────────╮",
                "│ ✓  docker   Docker version 29.8.2          │",
                "│ ✓  compose  Docker Compose version v2.40.0 │",
                "│ ✓  memory   16 GiB                         │",
                "│ ✗  disk     4 GiB free                     │",
                "│ ●  network  no answer from github.com      │",
                "╰────────────────────────────────────────────╯",
                "Fix disk, then run nobs setup again.",
            ]
            .join("\n")
        );
        let passing = &list[..3];
        assert!(plain(&crate::checks_text(passing, "preflight", COLOUR)).ends_with('╯'));
        assert_eq!(
            crate::checks_text(&list, "preflight", None),
            crate::check_lines(&list).join("\n")
        );
    }

    fn alert(name: &str, severity: &str, device: &str, state: &str, silenced: bool) -> Alert {
        Alert {
            labels: BTreeMap::from([
                ("alertname".to_string(), name.to_string()),
                ("severity".to_string(), severity.to_string()),
                ("device".to_string(), device.to_string()),
            ]),
            state: state.to_string(),
            silenced,
            inhibited: false,
            starts_at: "2026-11-06T10:00:00.000Z".to_string(),
            silenced_by: Vec::new(),
            annotations: BTreeMap::new(),
        }
    }

    #[test]
    fn alerts_mark_each_state_and_say_how_many_fire() {
        let now = 1_793_959_500;
        let alerts = [
            alert("BgpSessionNotUp", "critical", "srl1", "active", false),
            alert("InterfaceDown", "warning", "srl2", "suppressed", true),
        ];
        let out = crate::alerts_table(&alerts, &nobs_core::names::Names::default(), now, COLOUR);
        assert_eq!(
            plain(&out),
            [
                "╭─ alerts ──────────────────────────────────────────────────────╮",
                "│ ALERTNAME        SEVERITY  DEVICE / TARGET  STATE       AGE   │",
                "│ BgpSessionNotUp  critical  srl1             ▲ firing    5m 0s │",
                "│ InterfaceDown    warning   srl2             ▲ silenced  5m 0s │",
                "╰───────────────────────────────────────────────────────────────╯",
                "1 alert firing. Run nobs to follow the alerts on the screen.",
            ]
            .join("\n")
        );
        assert!(out.contains("\x1b[31m▲ firing\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[2m▲ silenced\x1b[0m"), "{out:?}");
    }

    #[test]
    fn silences_mark_each_state_in_its_role_colour() {
        let silence = |id: &str, state: &str| Silence {
            id: id.to_string(),
            state: state.to_string(),
            starts_at: "2026-11-06T10:00:00.000Z".to_string(),
            ends_at: "2026-11-06T11:00:00.000Z".to_string(),
            matchers: vec![("device".to_string(), "srl1".to_string())],
            created_by: "nobs".to_string(),
            comment: String::new(),
        };
        let silences = [
            silence("0123456789abcdef", "active"),
            silence("fedcba9876543210", "expired"),
        ];
        let out = crate::silences_table(&silences, 1_793_959_500, COLOUR);
        assert_eq!(
            plain(&out),
            [
                "╭─ silences ──────────────────────────────────────────────────────────────────────────╮",
                "│ ID             STATE      STARTS (UTC)  ENDS (UTC)  REMAINING  MATCHERS     CREATOR │",
                "│ 0123456789ab…  ● active   10:00:00      11:00:00    55m 0s     device=srl1  nobs    │",
                "│ fedcba987654…  ○ expired  10:00:00      11:00:00    55m 0s     device=srl1  nobs    │",
                "╰─────────────────────────────────────────────────────────────────────────────────────╯",
            ]
            .join("\n")
        );
        assert!(out.contains("\x1b[33m● active\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[2m○ expired\x1b[0m"), "{out:?}");
    }

    #[test]
    fn scenarios_mark_each_state_in_its_role_colour() {
        let row = |id: &str, state: &str| ScenarioRow {
            id: id.to_string(),
            name: "bgp-flap".to_string(),
            state: state.to_string(),
            elapsed_secs: "12".to_string(),
            degraded: "no".to_string(),
        };
        let out = crate::table(&[row("a1", "running"), row("b2", "stopped")], COLOUR);
        assert_eq!(
            plain(&out),
            [
                "╭─ scenarios ────────────────────────────────╮",
                "│ ID  NAME      STATE      ELAPSED  DEGRADED │",
                "│ a1  bgp-flap  ● running  12s      no       │",
                "│ b2  bgp-flap  ○ stopped  12s      no       │",
                "╰────────────────────────────────────────────╯",
            ]
            .join("\n")
        );
        assert!(out.contains("\x1b[32m● running\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[2m○ stopped\x1b[0m"), "{out:?}");
    }

    #[test]
    fn the_devices_are_a_box_with_a_header() {
        let device = |name: &str, site: Option<&str>, maintenance: bool| Device {
            name: name.to_string(),
            kind: Some("srlinux".to_string()),
            site: site.map(String::from),
            role: None,
            asn: None,
            maintenance,
            interfaces: Vec::new(),
            sessions: Vec::new(),
        };
        let devices = [
            device("srl1", Some("lab"), false),
            device("srl2", None, true),
        ];
        let out = crate::devices_table(&devices, COLOUR);
        assert_eq!(
            plain(&out),
            [
                "╭─ devices ────────────────────────╮",
                "│ NAME  KIND     SITE  ROLE  MAINT │",
                "│ srl1  srlinux  lab   —     no    │",
                "│ srl2  srlinux  —     —     yes   │",
                "╰──────────────────────────────────╯",
            ]
            .join("\n")
        );
    }

    #[test]
    fn the_addresses_are_a_box_without_a_header() {
        let out = plain(&crate::addresses_table(COLOUR, &|_| None));
        assert_eq!(
            out,
            [
                "╭─ addresses ──────────────────────────────────╮",
                "│ grafana                http://localhost:3000 │",
                "│ metrics (Prometheus)   http://localhost:9090 │",
                "│ logs (Loki)            http://localhost:3001 │",
                "│ alerts (Alertmanager)  http://localhost:9093 │",
                "│ sot (Infrahub)         http://localhost:8000 │",
                "│ flows (Prefect)        http://localhost:4200 │",
                "│ sonda                  http://localhost:8085 │",
                "╰──────────────────────────────────────────────╯",
            ]
            .join("\n")
        );
    }

    #[test]
    fn the_addresses_after_up_are_the_resolved_ones_and_linked_only_when_styled() {
        let given = |name: &str| (name == "METRICS_URL").then(|| "http://m:9".to_string());
        let defaults =
            nobs_core::status::SERVICES.map(|row| [row.label(), row.default.to_string()]);
        assert_eq!(
            crate::addresses_table(None, &|_| None),
            crate::pad_lines(&defaults)
        );
        let out = crate::addresses_table(None, &given);
        assert!(out.contains("metrics (Prometheus)   http://m:9"), "{out}");
        assert!(!out.contains('\x1b'));
        let styled = crate::addresses_table(COLOUR, &given);
        assert!(styled.contains("\x1b]8;;http://m:9\x1b\\http://m:9\x1b]8;;\x1b\\"));
        assert!(plain(&styled).contains("│ metrics (Prometheus)   http://m:9            │"));
    }

    #[test]
    fn the_flap_says_what_goes_down_and_what_follows_in_a_box_or_in_plain_lines() {
        let flap = crate::SimulatedFlap {
            device: "srl1",
            interface: "ethernet-1/1",
            down: "60s",
            up: "30s",
            duration: "4m",
            peers: &["10.1.2.2"],
        };
        let styled = crate::flap_story(&flap, COLOUR);
        assert_eq!(
            plain(&styled),
            [
                "╭─ flap · srl1 ethernet-1/1 · 1 BGP session ────────────────────────────────────────────────────────────────╮",
                "│ ✓  srl1 ethernet-1/1        is up for 30s, then down for 60s, in turn until 4m are over, in the simulator │",
                "│ ✓  the session to 10.1.2.2  follows                                                                       │",
                "╰───────────────────────────────────────────────────────────────────────────────────────────────────────────╯",
                "flap started; ends in about 4m",
            ]
            .join("\n")
        );
        let out = crate::flap_story(&flap, None);
        assert_eq!(
            out,
            "srl1 ethernet-1/1 is up for 30s, then down for 60s, in turn until 4m are over, in the simulator\nthe session to 10.1.2.2 follows\nflap started; ends in about 4m"
        );
    }

    #[test]
    fn sot_load_is_a_box_with_its_node_count_or_the_plain_table_and_the_done_line() {
        let seed = nobs_core::infrahub::Seed {
            rows: vec![
                ("WorkshopDevice".to_string(), 2, 0),
                ("WorkshopInterface".to_string(), 0, 8),
            ],
        };
        let done = "Done: 10 nodes across 2 types. Open Infrahub at http://localhost:8000.";
        assert_eq!(
            plain(&crate::seed_table(&seed, done, COLOUR)),
            [
                "╭─ sot load · 10 nodes ──────────────────────╮",
                "│ NODE TYPE          CREATED  UPDATED  TOTAL │",
                "│ WorkshopDevice     2        0        2     │",
                "│ WorkshopInterface  0        8        8     │",
                "╰────────────────────────────────────────────╯",
                done,
            ]
            .join("\n")
        );
        assert_eq!(
            crate::seed_table(&seed, done, None),
            format!("Node type          Created  Updated  Total\nWorkshopDevice     2        0        2\nWorkshopInterface  0        8        8\n{done}")
        );
    }

    #[test]
    fn the_addresses_after_up_are_the_ones_status_shows() {
        let given = |name: &str| {
            (name == "INFRAHUB_ADDRESS").then(|| "http://infrahub-server:8000".to_string())
        };
        let urls = nobs_core::status::Urls::from_lookup(&[&given]);
        let probes: Vec<Probe> = nobs_core::status::targets(&urls)
            .into_iter()
            .map(|target| Probe {
                target,
                state: Probed::Ok,
            })
            .collect();
        let status = crate::status_table(&probes, "packt", None);
        let out = crate::addresses_table(None, &given);
        assert!(
            out.contains("sot (Infrahub)         http://localhost:8000"),
            "{out}"
        );
        assert!(!out.contains("infrahub-server"), "{out}");
        for line in out.lines() {
            assert!(status.contains(line.trim_end()), "{line}\n{status}");
        }
    }

    #[test]
    fn environment_show_is_a_box_named_after_the_environment() {
        let dir = Path::new("../tests/fixtures/env-one");
        let located = nobs_core::locate::locate(dir, Some(dir)).unwrap();
        let out = plain(&crate::environment_table(
            &located,
            Path::new("/labs"),
            "interfaces, BGP sessions",
            COLOUR,
        ));
        assert_eq!(
            out,
            [
                "╭─ environment · nobs-t-one ─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮",
                "│ name           nobs-t-one                                                                                                                      │",
                "│ title          Environment one                                                                                                                 │",
                "│ folder         /labs/../tests/fixtures/env-one                                                                                                 │",
                "│ file           nobs.toml                                                                                                                       │",
                "│ sot            infrahub; schema infrahub/schema.yml                                                                                            │",
                "│ devices        simulated (read and checked; shown only, it does not change how nobs reaches devices); network env-nobs-t-one                   │",
                "│ observability  metrics prometheus, logs loki, alerts alertmanager (read and checked; addresses come from METRICS_URL, LOGS_URL and ALERTS_URL) │",
                "│ found          interfaces, BGP sessions                                                                                                        │",
                "│ services       compose; file docker-compose.yml; project nobs-t-one                                                                            │",
                "│ actions        read allow, write allow (read and checked; every action follows it)                                                             │",
                "│ extras         [workshop] block: nobs workshop rca, evidence, cycle, page, try-it, reset, preflight                                            │",
                "╰────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯",
            ]
            .join("\n")
        );
    }

    #[test]
    fn environment_show_at_100_columns_is_a_clean_box_no_wider_than_the_terminal() {
        let dir = Path::new("../tests/fixtures/env-one");
        let located = nobs_core::locate::locate(dir, Some(dir)).unwrap();
        let out = fits(
            &crate::environment_table(&located, Path::new("/labs"), "nothing yet", at(100)),
            100,
        );
        assert_eq!(
            out,
            [
                "╭─ environment · nobs-t-one ───────────────────────────────────────────────────────────────────────╮",
                "│ name           nobs-t-one                                                                        │",
                "│ title          Environment one                                                                   │",
                "│ folder         /labs/../tests/fixtures/env-one                                                   │",
                "│ file           nobs.toml                                                                         │",
                "│ sot            infrahub; schema infrahub/schema.yml                                              │",
                "│ devices        simulated (read and checked; shown only, it does not change how nobs reaches      │",
                "│                devices); network env-nobs-t-one                                                  │",
                "│ observability  metrics prometheus, logs loki, alerts alertmanager (read and checked; addresses   │",
                "│                come from METRICS_URL, LOGS_URL and ALERTS_URL)                                   │",
                "│ found          nothing yet                                                                       │",
                "│ services       compose; file docker-compose.yml; project nobs-t-one                              │",
                "│ actions        read allow, write allow (read and checked; every action follows it)               │",
                "│ extras         [workshop] block: nobs workshop rca, evidence, cycle, page, try-it, reset,        │",
                "│                preflight                                                                         │",
                "╰──────────────────────────────────────────────────────────────────────────────────────────────────╯",
            ]
            .join("\n")
        );
        assert_eq!(out.lines().next().unwrap().chars().count(), 100);
    }

    #[test]
    fn the_environment_list_is_a_box_with_a_header() {
        let found = [
            Found::Readable {
                name: "packt".to_string(),
                title: "Packt workshop".to_string(),
                folder: PathBuf::from("/labs/packt"),
            },
            Found::Readable {
                name: "book".to_string(),
                title: "Book lab".to_string(),
                folder: PathBuf::from("/labs/book"),
            },
        ];
        let out = crate::environments_box(COLOUR.unwrap(), &found);
        assert_eq!(
            plain(&out),
            [
                "╭─ environments ─────────────────────╮",
                "│ NAME   TITLE           FOLDER      │",
                "│ packt  Packt workshop  /labs/packt │",
                "│ book   Book lab        /labs/book  │",
                "╰────────────────────────────────────╯",
            ]
            .join("\n")
        );
    }

    #[test]
    fn the_environment_list_folds_the_reason_of_a_refused_folder_in_the_title_column() {
        let found = [
            Found::Readable {
                name: "autocon5".to_string(),
                title: "Autocon5".to_string(),
                folder: PathBuf::from("/home/me/ws/autocon5"),
            },
            Found::Readable {
                name: "packt".to_string(),
                title: "Packt workshop".to_string(),
                folder: PathBuf::from("/home/me/ws/packt"),
            },
            Found::Refused {
                name: "old-lab".to_string(),
                folder: PathBuf::from("/home/me/ws/old-lab"),
                reason: "kind: no longer used; nobs.toml now describes an environment".to_string(),
            },
        ];
        let out = crate::environments_box(at(60).unwrap(), &found);
        assert_eq!(
            fits(&out, 60),
            [
                "╭─ environments ───────────────────────────────────────────╮",
                "│ NAME      TITLE                     FOLDER               │",
                "│ autocon5  Autocon5                  /home/me/ws/autocon5 │",
                "│ packt     Packt workshop            /home/me/ws/packt    │",
                "│ old-lab   refused: kind: no longer  /home/me/ws/old-lab  │",
                "│           used; nobs.toml now                            │",
                "│           describes an environment                       │",
                "╰──────────────────────────────────────────────────────────╯",
            ]
            .join("\n")
        );
    }

    #[test]
    fn the_environment_list_narrows_the_title_to_20_cells_before_it_cuts_a_folder() {
        let found = [
            Found::Readable {
                name: "leaf-spine".to_string(),
                title: "Leaf and spine".to_string(),
                folder: PathBuf::from("/home/me/workshops/lab-notes/leaf-spine"),
            },
            Found::Refused {
                name: "broken-lab".to_string(),
                folder: PathBuf::from("/home/me/workshops/lab-notes/broken-lab"),
                reason: "kind: no longer used; nobs.toml now describes an environment".to_string(),
            },
        ];
        let out = crate::environments_box(at(80).unwrap(), &found);
        assert_eq!(
            fits(&out, 80),
            [
                "╭─ environments ───────────────────────────────────────────────────────────────╮",
                "│ NAME        TITLE                    FOLDER                                  │",
                "│ leaf-spine  Leaf and spine           /home/me/workshops/lab-notes/leaf-spine │",
                "│ broken-lab  refused: kind: no        /home/me/workshops/lab-notes/broken-lab │",
                "│             longer used; nobs.toml                                           │",
                "│             now describes an                                                 │",
                "│             environment                                                      │",
                "╰──────────────────────────────────────────────────────────────────────────────╯",
            ]
            .join("\n")
        );
        let out = crate::environments_box(at(60).unwrap(), &found);
        assert_eq!(
            fits(&out, 60),
            [
                "╭─ environments ───────────────────────────────────────────╮",
                "│ NAME        TITLE                 FOLDER                 │",
                "│ leaf-spine  Leaf and spine        /home/me/workshops/la… │",
                "│ broken-lab  refused: kind: no     /home/me/workshops/la… │",
                "│             longer used;                                 │",
                "│             nobs.toml now                                │",
                "│             describes an                                 │",
                "│             environment                                  │",
                "╰──────────────────────────────────────────────────────────╯",
            ]
            .join("\n")
        );
    }

    #[test]
    fn a_link_drops_control_characters_from_its_url() {
        assert_eq!(
            link("http://a\x1b]8;;x\x07\n:1", "a"),
            "\x1b]8;;http://a]8;;x:1\x1b\\a\x1b]8;;\x1b\\"
        );
    }
}
