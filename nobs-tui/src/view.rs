use std::time::Instant;

use nobs_core::sonda::{plays, pretty};
use nobs_core::status::without_login;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use crate::data::{Model, Prompt};
use crate::keymap;
use crate::screen::{
    border_below, column, cut_words, framed, marked_width, rows_mark, table, table_room, table_row,
    whole_hints, widest, wrapped, Column, Keep, TableRow, GUTTER, OPENS_WIDTH,
};
use crate::theme::{text_width, Theme};

const PLAYS: &str = "plays";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Scenarios,
    Details,
}

pub fn draw_in(
    frame: &mut Frame,
    area: Rect,
    model: &Model,
    now: Instant,
    focus: Option<Part>,
    behind: Option<Part>,
    theme: Theme,
) {
    let [top, left, right, bottom] = panes(area);
    frame.render_widget(
        Paragraph::new(top_line(model, now, usize::from(top.width), theme)),
        top,
    );
    let block = framed(theme, focus == Some(Part::Scenarios));
    let rows = block.inner(left);
    frame.render_widget(block, left);
    scenarios(frame, rows, model, theme);
    let block = framed(theme, focus == Some(Part::Details));
    let inner = block.inner(right);
    frame.render_widget(block, right);
    let mut lines = details_lines(model, inner.width);
    if let Some(first) = lines.first_mut().filter(|_| model.show_body().is_some()) {
        if let Some(rest) = first.to_string().strip_prefix(PLAYS) {
            *first = Line::from(vec![
                Span::styled(PLAYS, theme.dim()),
                Span::raw(rest.to_string()),
            ]);
        }
    }
    let (room, total) = (usize::from(inner.height), lines.len());
    let first = model.details_scroll().min(total.saturating_sub(room));
    let shown: Vec<Line> = lines.into_iter().skip(first).collect();
    frame.render_widget(Paragraph::new(shown), inner);
    rows_mark(frame, border_below(inner), first, room, total);
    frame.render_widget(
        Paragraph::new(bottom_line(
            model,
            now,
            usize::from(bottom.width),
            behind == Some(Part::Details),
            theme,
        )),
        bottom,
    );
}

// The borders, the selection mark, NAME, a running STATE and the open mark.
const TABLE_LEAST: u16 = 20;

fn panes(area: Rect) -> [Rect; 4] {
    let [top, middle, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(middle);
    if left.width >= TABLE_LEAST {
        return [top, left, right, bottom];
    }
    let [left, right] =
        Layout::horizontal([Constraint::Length(TABLE_LEAST), Constraint::Min(0)]).areas(middle);
    [top, left, right, bottom]
}

pub(crate) fn details_overflow(model: &Model, area: Rect) -> usize {
    let [_, _, right, _] = panes(area);
    let inner = Block::bordered().inner(right);
    details_lines(model, inner.width)
        .len()
        .saturating_sub(usize::from(inner.height))
}

pub(crate) fn shown_rows(area: Rect, part: Part) -> usize {
    let [_, left, right, _] = panes(area);
    match part {
        Part::Scenarios => table_room(Block::bordered().inner(left)),
        Part::Details => usize::from(Block::bordered().inner(right).height),
    }
}

fn top_line(model: &Model, now: Instant, width: usize, theme: Theme) -> Line<'static> {
    let age = match model.refreshed_at() {
        Some(at) => format!("refreshed {}s ago", seconds(now, at)),
        None => "no answer yet".to_string(),
    };
    let server = &without_login(model.server());
    let error = model
        .error()
        .zip(model.error_at())
        .map(|(text, at)| (text, format!(" ({}s ago)", seconds(now, at))));
    let whole = error.as_ref().map(|(text, at)| format!("{text}{at}"));
    let red = theme.bad();
    let plain = [vec![server, age.as_str()], vec![server], Vec::new()]
        .into_iter()
        .filter(|plain| !plain.is_empty() || whole.is_some())
        .find(|plain| {
            let parts: Vec<&str> = plain.iter().copied().chain(whole.as_deref()).collect();
            text_width(&parts.join("  ")) <= width
        });
    let Some(plain) = plain else {
        return match error {
            Some((text, at)) => {
                let room = width.saturating_sub(at.chars().count());
                Line::from(Span::styled(
                    format!("{}{at}", cut_words(text, room, Keep::End)),
                    red,
                ))
            }
            None => Line::from(cut_words(server, width, Keep::Start)),
        };
    };
    let gap = if plain.is_empty() { "" } else { "  " };
    let mut spans: Vec<Span<'static>> = (!plain.is_empty())
        .then(|| Span::raw(plain.join("  ")))
        .into_iter()
        .collect();
    spans.extend(whole.map(|whole| Span::styled(format!("{gap}{whole}"), red)));
    Line::from(spans)
}

fn seconds(now: Instant, at: Instant) -> u64 {
    now.saturating_duration_since(at).as_secs()
}

fn scenarios(frame: &mut Frame, area: Rect, model: &Model, theme: Theme) {
    const TITLES: [&str; 5] = ["ID", "NAME", "STATE", "ELAPSED", "DEGRADED"];
    let cells: Vec<[String; 5]> = model
        .rows()
        .iter()
        .map(|row| {
            [
                row.id.chars().take(8).collect::<String>(),
                row.name.clone(),
                row.state.clone(),
                nobs_core::time::elapsed(&row.elapsed_secs),
                row.degraded.clone(),
            ]
        })
        .collect();
    let mut widths = widest(TITLES, &cells);
    widths[2] = widths[2].max(marked_width(&cells, 2));
    let room = usize::from(area.width).saturating_sub(GUTTER);
    let longest_name = cells
        .iter()
        .map(|row| text_width(&row[1]))
        .max()
        .unwrap_or(0);
    let mut kept = [true; 5];
    for leaving in [0, 4, 3, 2] {
        let used = (0..TITLES.len())
            .filter(|column| kept[*column])
            .map(|column| {
                let name = longest_name.max(TITLES[1].len());
                (if column == 1 { name } else { widths[column] }) + 1
            })
            .sum::<usize>()
            .saturating_sub(1)
            + OPENS_WIDTH;
        if used <= room {
            break;
        }
        kept[leaving] = false;
    }
    let shown: Vec<usize> = (0..TITLES.len()).filter(|column| kept[*column]).collect();
    let columns: Vec<Column> = shown
        .iter()
        .map(|&index| Column {
            grow: index == 1,
            right: index >= 3,
            ..column(TITLES[index], widths[index])
        })
        .collect();
    let rows = cells
        .into_iter()
        .map(|row| TableRow {
            opens: true,
            ..table_row(
                shown
                    .iter()
                    .map(|&index| match index {
                        2 => Line::from(theme.marked(&row[2], row[2].clone())),
                        _ => Line::from(row[index].clone()),
                    })
                    .collect(),
            )
        })
        .collect();
    let at = model.selected_index();
    table(
        frame,
        area,
        &columns,
        rows,
        at.unwrap_or(0),
        at.is_some(),
        theme,
    );
}

fn details_lines(model: &Model, width: u16) -> Vec<Line<'static>> {
    let mut lines: Vec<String> = model.show_body().map(plays).into_iter().collect();
    lines.extend(model.stats_body().map(stats_lines).unwrap_or_default());
    if let Some(show) = model.show_body() {
        lines.extend(pretty(show).lines().map(String::from));
    }
    lines
        .iter()
        .flat_map(|line| wrapped(line, usize::from(width)))
        .map(Line::from)
        .collect()
}

fn stats_lines(body: &str) -> Vec<String> {
    let text = pretty(body);
    match text
        .strip_prefix("{\n")
        .and_then(|inner| inner.strip_suffix("\n}"))
    {
        Some(fields) => fields.lines().map(field).collect(),
        None => text.lines().map(String::from).collect(),
    }
}

fn field(line: &str) -> String {
    let line = line.trim_start();
    let line = line.strip_suffix(',').unwrap_or(line);
    match line
        .strip_prefix('"')
        .and_then(|rest| rest.split_once("\": "))
    {
        Some((key, value)) => format!("{key}  {value}"),
        None => line.to_string(),
    }
}

fn bottom_line(
    model: &Model,
    now: Instant,
    width: usize,
    details_focused: bool,
    theme: Theme,
) -> Line<'static> {
    match model.prompt() {
        Prompt::Path(path) => Line::from(format!("load: {path}")),
        Prompt::None | Prompt::Load(_) | Prompt::Delete(_) => match model.status(now) {
            Some(status) => Line::from(status.to_string()),
            None => {
                let steps = !details_focused && model.can_step();
                let keys = keymap::sonda_line(steps, model.selected().is_some());
                let spans = whole_hints(&keys, width, theme).spans;
                Line::from(spans.into_iter().skip(1).collect::<Vec<_>>())
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    use super::*;
    use crate::data::Update;
    use crate::theme::Depth;

    const SERVER: &str = "http://127.0.0.1:18122";
    const STATES: [&str; 7] = [
        "pending",
        "running",
        "paused",
        "held",
        "unresolved",
        "finished",
        "stopped",
    ];
    const STATS: &str = r#"{"total_events":3359,"current_rate":1.0,"state":"running","errors":0}"#;
    const SHOW: &str = r#"{"config":{"rate":1}}"#;

    fn model(at: Instant) -> Model {
        let rows: Vec<String> = STATES
            .iter()
            .enumerate()
            .map(|(index, state)| {
                format!(
                    r#"{{"id":"{index}abcdefghij","name":"name-{index}","state":"{state}","elapsed_secs":{index},"degraded":false}}"#
                )
            })
            .collect();
        let mut model = Model::new(SERVER.to_string());
        model.apply(Update {
            at,
            list: Ok(format!(r#"{{"scenarios":[{}]}}"#, rows.join(","))),
            selected: Some((
                "0abcdefghij".to_string(),
                Ok(SHOW.to_string()),
                Ok(STATS.to_string()),
            )),
        });
        model
    }

    fn screen(model: &Model, now: Instant, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| {
                draw_in(
                    frame,
                    frame.area(),
                    model,
                    now,
                    Some(Part::Scenarios),
                    Some(Part::Scenarios),
                    theme(),
                )
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    fn theme() -> Theme {
        Theme::new(Depth::Ansi16)
    }

    fn press(model: &mut Model, code: KeyCode) {
        model.handle(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn line_of(lines: &[String], text: &str) -> usize {
        lines
            .iter()
            .position(|line| line.contains(text))
            .unwrap_or_else(|| panic!("{text} not in\n{}", lines.join("\n")))
    }

    #[test]
    fn the_top_line_holds_the_server_and_the_age_of_the_last_answer() {
        let at = Instant::now();

        let lines = screen(&model(at), at + Duration::from_secs(2), 100, 30);

        assert!(lines[0].contains(SERVER), "{}", lines[0]);
        assert!(lines[0].contains("refreshed 2s ago"), "{}", lines[0]);
    }

    #[test]
    fn the_top_line_says_no_answer_yet_before_the_first_answer() {
        let lines = screen(&Model::new(SERVER.to_string()), Instant::now(), 100, 30);

        assert!(lines[0].contains("no answer yet"), "{}", lines[0]);
    }

    #[test]
    fn the_top_line_holds_the_error_and_its_age_after_the_age_of_the_last_answer() {
        let at = Instant::now();
        let mut model = model(at);
        model.apply(Update {
            at: at + Duration::from_secs(1),
            list: Err("cannot reach http://sonda: refused".to_string()),
            selected: None,
        });

        let lines = screen(&model, at + Duration::from_secs(3), 100, 30);

        assert!(
            lines[0].contains("refreshed 3s ago  cannot reach http://sonda: refused (2s ago)"),
            "{}",
            lines[0]
        );
    }

    #[test]
    fn a_long_sonda_error_keeps_its_reason_and_its_age() {
        let at = Instant::now();
        let mut model = model(at);
        model.apply(Update {
            at: at + Duration::from_secs(1),
            list: Err(
                "cannot reach http://127.0.0.1:18122/scenarios: io: Connection refused (os error 61)"
                    .to_string(),
            ),
            selected: None,
        });

        let line = top_line(&model, at + Duration::from_secs(3), 60, theme());

        assert_eq!(
            line,
            Line::from(Span::styled(
                "… io: Connection refused (os error 61) (2s ago)",
                theme().bad()
            ))
        );
    }

    #[test]
    fn a_top_line_too_short_for_the_age_keeps_the_server_and_a_short_error() {
        let at = Instant::now();
        let mut model = model(at);
        model.apply(Update {
            at: at + Duration::from_secs(1),
            list: Err("refused".to_string()),
            selected: None,
        });

        let line = top_line(&model, at + Duration::from_secs(3), 40, theme());

        assert_eq!(
            line,
            Line::from(vec![
                Span::raw("http://127.0.0.1:18122"),
                Span::styled("  refused (2s ago)", theme().bad()),
            ])
        );
    }

    #[test]
    fn a_wide_error_takes_the_room_of_the_age_of_the_last_answer_and_is_cut_to_the_width() {
        for (error, width, expected) in [
            ("日本", 54, "http://127.0.0.1:18122  日本 (2s ago)"),
            ("日本 日本", 15, "… 日本 (2s ago)"),
        ] {
            let at = Instant::now();
            let mut model = model(at);
            model.apply(Update {
                at: at + Duration::from_secs(1),
                list: Err(error.to_string()),
                selected: None,
            });

            let line = top_line(&model, at + Duration::from_secs(3), width, theme());

            assert_eq!(line.to_string(), expected);
        }
    }

    #[test]
    fn the_table_holds_the_header_and_one_row_per_scenario_with_its_state() {
        let now = Instant::now();

        let lines = screen(&model(now), now, 100, 30);

        let header = &lines[line_of(&lines, "ID")];
        for column in ["NAME", "STATE", "ELAPSED", "DEGRADED"] {
            assert!(header.contains(column), "{header}");
        }
        for (index, state) in STATES.iter().enumerate() {
            let row = &lines[line_of(&lines, &format!("name-{index} "))];
            assert!(row.contains(&format!("{index}abcdefg ")), "{row}");
            assert!(row.contains(state), "{row}");
        }
    }

    #[test]
    fn every_sonda_title_and_cell_is_whole_at_60_and_100_columns() {
        let now = Instant::now();
        let titles = ["ID", "NAME", "STATE", "ELAPSED", "DEGRADED"];
        for width in 60..=100 {
            let lines = screen(&model(now), now, width, 15);
            let table = |line: &str| line.split('│').nth(1).unwrap_or_default().to_string();
            let top = line_of(&lines, "NAME");
            let header: Vec<String> = table(&lines[top])
                .split_whitespace()
                .map(String::from)
                .collect();
            let gone: Vec<&str> = titles
                .into_iter()
                .filter(|title| !header.iter().any(|kept| kept == title))
                .collect();
            assert!(
                ["ID", "DEGRADED", "ELAPSED"].starts_with(&gone),
                "{width}: {header:?}"
            );
            let kept: Vec<usize> = (0..5)
                .filter(|column| !gone.contains(&titles[*column]))
                .collect();
            assert_eq!(
                header,
                kept.iter()
                    .map(|column| titles[*column])
                    .collect::<Vec<_>>(),
                "{width}"
            );
            for (index, state) in STATES.iter().enumerate() {
                let cells = [
                    format!("{index}abcdefg"),
                    format!("name-{index}"),
                    (*state).to_string(),
                    format!("{index}s"),
                    "false".to_string(),
                ];
                let row = table(&lines[top + 1 + index]);
                let shown: Vec<&str> = row.trim_start_matches('▌').split_whitespace().collect();
                let mark = theme().glyph(crate::theme::state(state).mark);
                let expected: Vec<&str> = kept
                    .iter()
                    .flat_map(|column| match column {
                        2 => vec![mark, cells[2].as_str()],
                        _ => vec![cells[*column].as_str()],
                    })
                    .chain([theme().glyph(crate::theme::Mark::Step)])
                    .collect();
                assert_eq!(shown, expected, "{width}");
            }
            if width == 100 {
                assert!(gone.is_empty(), "{header:?}");
            }
        }
    }

    #[test]
    fn the_selected_row_is_marked() {
        let now = Instant::now();

        let lines = screen(&model(now), now, 100, 30);

        assert!(lines[line_of(&lines, "name-0")].contains("│▌ 0abcdefg"));
        assert!(!lines[line_of(&lines, "name-1")].contains('▌'));
        assert!(!lines.iter().any(|line| line.contains("│>")));
    }

    #[test]
    fn the_right_panel_holds_the_stats_lines_then_the_show_lines() {
        let now = Instant::now();

        let lines = screen(&model(now), now, 100, 30);

        let total = line_of(&lines, "total_events  3359");
        for text in ["current_rate  1.0", "errors  0", "state  \"running\""] {
            line_of(&lines, text);
        }
        assert!(line_of(&lines, nobs_core::sonda::UNREAD) < total);
        assert!(total < line_of(&lines, "\"config\": {"));
    }

    #[test]
    fn the_bottom_line_holds_the_keys() {
        let now = Instant::now();

        let lines = screen(&model(now), now, 100, 30);

        assert!(
            lines[29].starts_with("q quit  j/k select  r refresh  n load  d delete"),
            "{}",
            lines[29]
        );
    }

    #[test]
    fn the_bottom_line_holds_the_path_prompt_while_it_is_open() {
        let now = Instant::now();
        let mut model = model(now);
        press(&mut model, KeyCode::Char('n'));
        for typed in "a.yaml".chars() {
            press(&mut model, KeyCode::Char(typed));
        }

        let lines = screen(&model, now, 100, 30);

        assert!(lines[29].starts_with("load: a.yaml "), "{}", lines[29]);
    }

    #[test]
    fn the_delete_question_holds_the_name_and_leaves_the_view_as_it_was() {
        let now = Instant::now();
        let mut model = model(now);
        let before = screen(&model, now, 100, 30);
        press(&mut model, KeyCode::Char('d'));

        assert_eq!(model.question().unwrap(), "delete name-0? y/n");
        assert_eq!(screen(&model, now, 100, 30), before);
    }

    #[test]
    fn the_load_question_holds_the_file_and_the_simulator_and_leaves_the_view_as_it_was() {
        let now = Instant::now();
        let mut model = model(now);
        let before = screen(&model, now, 100, 30);
        model.ask_before_load(true);
        press(&mut model, KeyCode::Char('n'));
        for typed in "a.yaml".chars() {
            press(&mut model, KeyCode::Char(typed));
        }
        press(&mut model, KeyCode::Enter);

        let question = format!("load a.yaml into the simulator at {SERVER}? y/n");
        assert_eq!(model.question().unwrap(), question);
        assert_eq!(screen(&model, now, 100, 30), before);
    }

    #[test]
    fn the_bottom_line_holds_a_note_for_three_seconds() {
        let now = Instant::now();
        let mut model = model(now);
        model.note("loaded x1".to_string(), now);

        let within = screen(&model, now + Duration::from_secs(2), 100, 30);
        let after = screen(&model, now + Duration::from_secs(3), 100, 30);

        assert!(within[29].starts_with("loaded x1"), "{}", within[29]);
        assert!(
            after[29].starts_with("q quit  j/k select  r refresh  n load  d delete"),
            "{}",
            after[29]
        );
    }

    #[test]
    fn a_60_by_15_terminal_draws_without_a_panic() {
        let now = Instant::now();

        let lines = screen(&model(now), now, 60, 15);

        assert_eq!(lines.len(), 15);
    }
}
