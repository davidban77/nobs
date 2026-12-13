use std::io::{self, IsTerminal};

use nobs_core::look::{
    depth, glyph, role_sgr, sgr_or_faint, state, utf8, Depth, Mark, Role, State, BOLD, BORDER,
    RESET,
};
use nobs_core::preflight::{Check, Status};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Paint {
    pub depth: Depth,
    pub ascii: bool,
}

pub fn paint(terminal: bool, variable: impl Fn(&str) -> Option<String>) -> Option<Paint> {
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
    (depth != Depth::NoColor).then_some(Paint { depth, ascii })
}

pub fn stdout_paint() -> Option<Paint> {
    paint(io::stdout().is_terminal(), |name| std::env::var(name).ok())
}

pub struct Frame<'a> {
    pub title: &'a [&'a str],
    pub header: bool,
    pub states: &'a [usize],
    pub closing: Option<String>,
}

pub fn table<const N: usize>(paint: Option<Paint>, frame: Frame, lines: &[[String; N]]) -> String {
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
                    _ => Cell::plain(text),
                })
                .collect()
        })
        .collect();
    boxed(paint, &frame, rows)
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
                    text: format!("{} {}", glyph(mark, paint.ascii), check.status.word()),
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
        states: &[],
        closing,
    };
    boxed(paint, &frame, rows)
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
        self.text.chars().count()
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

fn painted(start: &str, text: &str) -> String {
    if start.is_empty() || text.is_empty() {
        text.to_string()
    } else {
        format!("{start}{text}{RESET}")
    }
}

fn boxed(paint: Paint, frame: &Frame, rows: Vec<Vec<Cell>>) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(Cell::width)
                .max()
                .unwrap_or(0)
        })
        .collect();
    let title = frame.title.join(if paint.ascii { " - " } else { " · " });
    let content = widths.iter().sum::<usize>() + 2 * columns.saturating_sub(1);
    let inner = content.max(title.chars().count() + 2);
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
            across.repeat(inner - title.chars().count() - 1),
            corners[1]
        )),
    )];
    for (index, row) in rows.iter().enumerate() {
        let mut used = 0;
        let mut line = String::new();
        for (column, cell) in row.iter().enumerate() {
            if column > 0 {
                line.push_str("  ");
                used += 2;
            }
            let start = match frame.header && index == 0 {
                true => header_start.as_str(),
                false => cell.start.as_str(),
            };
            line.push_str(&painted(start, &cell.text));
            line.push_str(&" ".repeat(widths[column] - cell.width()));
            used += widths[column];
        }
        line.push_str(&" ".repeat(inner - used));
        out.push(format!(
            "{} {line} {}",
            edge(side.to_string()),
            edge(side.to_string())
        ));
    }
    out.push(edge(format!(
        "{}{}{}",
        corners[2],
        across.repeat(inner + 2),
        corners[3]
    )));
    if let Some(closing) = &frame.closing {
        out.push(closing.clone());
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use nobs_core::alertmanager::{Alert, Silence};
    use nobs_core::sonda::ScenarioRow;
    use nobs_core::sot::Device;
    use nobs_core::status::{Probe, Service, State as Probed, Target};

    use super::*;

    const COLOUR: Option<Paint> = Some(Paint {
        depth: Depth::Ansi16,
        ascii: false,
    });

    fn plain(styled: &str) -> String {
        let mut out = String::new();
        let mut chars = styled.chars();
        while let Some(char) = chars.next() {
            if char == '\x1b' {
                chars.by_ref().find(|char| *char == 'm');
            } else {
                out.push(char);
            }
        }
        let widths: Vec<usize> = out
            .lines()
            .filter(|line| line.starts_with(['╭', '│', '╰', '+', '|']))
            .map(|line| line.chars().count())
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
            paint(true, variables(&env)),
            Some(Paint {
                depth: Depth::TrueColor,
                ascii: false
            })
        );
        assert_eq!(
            paint(true, variables(&[UTF8, ("TERM", "xterm-256color")])),
            Some(Paint {
                depth: Depth::Ansi256,
                ascii: false
            })
        );
    }

    #[test]
    fn a_pipe_is_never_painted() {
        assert_eq!(
            paint(false, variables(&[UTF8, ("COLORTERM", "truecolor")])),
            None
        );
    }

    #[test]
    fn a_set_no_color_is_not_painted_and_an_empty_one_is() {
        assert_eq!(paint(true, variables(&[UTF8, ("NO_COLOR", "1")])), None);
        assert_eq!(
            paint(true, variables(&[UTF8, ("NO_COLOR", "")])),
            Some(Paint {
                depth: Depth::Ansi16,
                ascii: false
            })
        );
    }

    #[test]
    fn a_locale_that_is_not_utf8_is_painted_in_ascii() {
        assert_eq!(
            paint(true, variables(&[("LANG", "C")])),
            Some(Paint {
                depth: Depth::Ansi16,
                ascii: true
            })
        );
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
            closing: closing.map(String::from),
        }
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
                "╭─ this machine ────────────────╮",
                "│ ✓ ok    docker  Docker 29.8.2 │",
                "│ ● warn  memory  7 GiB         │",
                "│ ✗ fail  disk    4 GiB free    │",
                "╰───────────────────────────────╯",
                "Fix disk.",
            ]
            .join("\n")
        );
        assert!(out.contains("\x1b[32m✓ ok\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[33m● warn\x1b[0m"), "{out:?}");
        assert!(out.contains("\x1b[31m✗ fail\x1b[0m"), "{out:?}");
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
                Probed::Down("no answer".to_string()),
            ),
            probe(Service::Metrics, "http://localhost:9090", Probed::Ok),
        ]
    }

    #[test]
    fn status_with_a_service_down_is_a_box_named_after_the_environment_with_a_closing_line() {
        let out = crate::status_table(&probes(), "packt", COLOUR);
        assert_eq!(
            plain(&out),
            [
                "╭─ packt · 3 services ────────────────────────────────────────────╮",
                "│ Service               URL                    State              │",
                "│ grafana               http://localhost:3000  ● ok               │",
                "│ logs (Loki)           http://localhost:3001  ● down (no answer) │",
                "│ metrics (Prometheus)  http://localhost:9090  ● ok               │",
                "╰─────────────────────────────────────────────────────────────────╯",
                "1 of 3 services is not up yet. Run nobs status again in a few seconds.",
            ]
            .join("\n")
        );
        assert!(out.contains("\x1b[31m● down (no answer)\x1b[0m"), "{out:?}");
    }

    #[test]
    fn status_without_paint_is_the_plain_table_and_with_every_service_up_has_no_closing_line() {
        let plain_table = crate::status_table(&probes(), "packt", None);
        assert!(plain_table.starts_with("Service "), "{plain_table}");
        assert!(!plain_table.contains('│'), "{plain_table}");
        let up = [probe(Service::Grafana, "http://localhost:3000", Probed::Ok)];
        let out = plain(&crate::status_table(&up, "packt", COLOUR));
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
                "╭─ this machine ──────────────────────────────────╮",
                "│ ✓ ok    docker   Docker version 29.8.2          │",
                "│ ✓ ok    compose  Docker Compose version v2.40.0 │",
                "│ ✓ ok    memory   16 GiB                         │",
                "│ ✗ fail  disk     4 GiB free                     │",
                "│ ● warn  network  no answer from github.com      │",
                "╰─────────────────────────────────────────────────╯",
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
        let out = crate::alerts_table(&alerts, now, COLOUR);
        assert_eq!(
            plain(&out),
            [
                "╭─ alerts ──────────────────────────────────────────────────────╮",
                "│ Alertname        Severity  Device / target  State       Age   │",
                "│ BgpSessionNotUp  critical  srl1             ▲ firing    5m00s │",
                "│ InterfaceDown    warning   srl2             ▲ silenced  5m00s │",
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
                "│ ID             State      Starts (UTC)  Ends (UTC)  Remaining  Matchers     Creator │",
                "│ 0123456789ab…  ● active   10:00:00      11:00:00    55m0s      device=srl1  nobs    │",
                "│ fedcba987654…  ○ expired  10:00:00      11:00:00    55m0s      device=srl1  nobs    │",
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
                "│ a1  bgp-flap  ● running  12       no       │",
                "│ b2  bgp-flap  ○ stopped  12       no       │",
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
        let out = plain(&crate::addresses_table(COLOUR));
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
    fn environment_show_is_a_box_named_after_the_environment() {
        let dir = Path::new("../tests/fixtures/env-one");
        let located = nobs_core::locate::locate(dir, Some(dir)).unwrap();
        let out = plain(&crate::environment_table(
            &located,
            Path::new("/labs"),
            COLOUR,
        ));
        assert_eq!(
            out,
            [
                "╭─ environment · nobs-t-one ──────────────────────────────────────────────────────────────────────────────────╮",
                "│ name           nobs-t-one                                                                                   │",
                "│ title          Environment one                                                                              │",
                "│ folder         /labs/../tests/fixtures/env-one                                                              │",
                "│ file           nobs.toml                                                                                    │",
                "│ sot            infrahub; schema infrahub/schema.yml                                                         │",
                "│ devices        simulated (read and checked; used by a later part); network env-nobs-t-one                   │",
                "│ observability  metrics prometheus, logs loki, alerts alertmanager (read and checked; found by a later part) │",
                "│ services       compose; file docker-compose.yml; project nobs-t-one                                         │",
                "│ actions        read allow, write ask (read and checked; honoured by a later part)                           │",
                "│ extras         [workshop] block: nobs workshop rca, evidence, cycle, page, try-it, reset, preflight         │",
                "╰─────────────────────────────────────────────────────────────────────────────────────────────────────────────╯",
            ]
            .join("\n")
        );
    }

    #[test]
    fn the_environment_list_is_a_box_with_a_header() {
        let found = [
            (
                "packt".to_string(),
                "Packt workshop".to_string(),
                PathBuf::from("/labs/packt"),
            ),
            (
                "book".to_string(),
                "Book lab".to_string(),
                PathBuf::from("/labs/book"),
            ),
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
}
