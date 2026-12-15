use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::symbols::{self, bar, Marker};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Chart, Dataset, GraphType, Paragraph, Sparkline, Widget};
use ratatui::Frame;

use crate::devices::clock_of;
use crate::theme::Theme;

pub const NO_DATA: &str = "no data yet";

const COLLECTING: &str = "collecting data";

const UNICODE_BARS: bar::Set = bar::Set {
    empty: "▁",
    ..symbols::bar::NINE_LEVELS
};

const ASCII_BARS: bar::Set = bar::Set {
    full: "#",
    seven_eighths: "*",
    three_quarters: "+",
    five_eighths: "=",
    half: "-",
    three_eighths: ":",
    one_quarter: ".",
    one_eighth: ".",
    empty: "_",
};

fn bars(theme: Theme) -> bar::Set<'static> {
    if theme.ascii() {
        ASCII_BARS
    } else {
        UNICODE_BARS
    }
}

fn top(values: &[Option<f64>]) -> f64 {
    values.iter().flatten().copied().fold(1.0, f64::max)
}

fn sparkline(values: &[Option<f64>], style: Style, theme: Theme) -> Sparkline<'static> {
    let data: Vec<Option<u64>> = values
        .iter()
        .map(|value| value.map(|value| value.max(0.0).round() as u64))
        .collect();
    Sparkline::default()
        .data(data)
        .max(top(values).ceil() as u64)
        .bar_set(bars(theme))
        .absent_value_symbol(" ")
        .style(style)
}

pub fn spark(values: &[Option<f64>], width: u16, style: Style, theme: Theme) -> Line<'static> {
    if values.iter().all(Option::is_none) {
        return Line::styled(NO_DATA, theme.dim());
    }
    let area = Rect::new(0, 0, width, 1);
    let mut buffer = Buffer::empty(area);
    let newest = values
        .iter()
        .rposition(Option::is_some)
        .map_or(0, |at| at + 1);
    let shown = &values[newest.saturating_sub(usize::from(width))..newest];
    let shown = &shown[shown.iter().position(Option::is_some).unwrap_or(0)..];
    let used = u16::try_from(shown.len()).unwrap_or(width);
    let lead = width - used;
    sparkline(shown, style, theme).render(Rect::new(lead, 0, used, 1), &mut buffer);
    let text: String = (lead..width).map(|x| buffer[(x, 0)].symbol()).collect();
    let mut spans = Vec::new();
    if lead > 0 {
        spans.push(Span::styled(
            bars(theme).empty.repeat(usize::from(lead)),
            theme.dim(),
        ));
    }
    spans.push(Span::raw(text));
    Line::from(spans).style(style)
}

pub fn short(value: f64) -> String {
    let (scaled, unit) = match value.abs() {
        size if size >= 1e9 => (value / 1e9, "G"),
        size if size >= 1e6 => (value / 1e6, "M"),
        size if size >= 1e3 => (value / 1e3, "k"),
        _ => (value, ""),
    };
    if unit.is_empty() || scaled.abs() >= 100.0 {
        format!("{scaled:.0}{unit}")
    } else {
        format!("{scaled:.1}{unit}")
    }
}

pub fn chart(frame: &mut Frame, area: Rect, points: &[(i64, f64)], span: (i64, i64), theme: Theme) {
    if points.len() < 2 {
        frame.render_widget(Paragraph::new(Line::styled(COLLECTING, theme.dim())), area);
        return;
    }
    let max = points.iter().map(|(_, value)| *value).fold(1.0, f64::max);
    let heights = [max, max * 2.0 / 3.0, max / 3.0, 0.0].map(short);
    let (start, end) = span;
    if theme.ascii() {
        let width = heights.iter().map(String::len).max().unwrap_or(0) + 1;
        let [labels, plot] = Layout::horizontal([
            Constraint::Length(u16::try_from(width).unwrap_or(u16::MAX)),
            Constraint::Min(0),
        ])
        .areas(area);
        let last = usize::from(area.height.saturating_sub(1));
        let mut lines = vec![Line::raw(""); usize::from(area.height)];
        for (step, text) in heights.iter().enumerate() {
            lines[last * step / 3] =
                Line::styled(format!("{text:>w$}", w = width - 1), theme.dim());
        }
        frame.render_widget(Paragraph::new(lines), labels);
        let columns = usize::from(plot.width);
        let mut values = vec![None; columns];
        for &(at, value) in points.iter().filter(|(at, _)| (start..=end).contains(at)) {
            let column =
                i128::from(at - start) * columns as i128 / i128::from((end - start).max(1));
            if let Some(cell) = values.get_mut((column as usize).min(columns.saturating_sub(1))) {
                *cell = Some(value);
            }
        }
        frame.render_widget(sparkline(&values, theme.accent(), theme), plot);
        return;
    }
    let drawn: Vec<(f64, f64)> = points
        .iter()
        .map(|&(at, value)| (at as f64, value))
        .collect();
    let times = [0, 1, 2].map(|step| {
        let at = start + (end - start) * step / 2;
        Span::styled(clock_of(at * 1_000_000_000)[..5].to_string(), theme.dim())
    });
    let mut ys = heights.map(|text| Span::styled(text, theme.dim()));
    ys.reverse();
    let dataset = Dataset::default()
        .marker(Marker::Braille)
        .graph_type(GraphType::Line)
        .style(theme.accent())
        .data(&drawn);
    let chart = Chart::new(vec![dataset])
        .x_axis(
            Axis::default()
                .bounds([start as f64, end as f64])
                .labels(times)
                .style(theme.dim()),
        )
        .y_axis(
            Axis::default()
                .bounds([0.0, max])
                .labels(ys)
                .style(theme.dim()),
        );
    frame.render_widget(chart, area);
}

pub fn dash(theme: Theme) -> &'static str {
    if theme.ascii() {
        "-"
    } else {
        "—"
    }
}

pub fn bar(up: usize, of: usize, width: usize, theme: Theme) -> Vec<Span<'static>> {
    if of == 0 {
        return vec![Span::styled(
            format!("{:<width$}", dash(theme)),
            theme.dim(),
        )];
    }
    let count = format!(" {up}/{of}");
    let cells = width.saturating_sub(count.chars().count());
    let filled = cells * up.min(of) / of;
    let (full, empty) = if theme.ascii() {
        ("#", ".")
    } else {
        ("█", "░")
    };
    let style = if up >= of {
        theme.good()
    } else {
        theme.warning()
    };
    vec![
        Span::styled(
            format!("{}{}", full.repeat(filled), empty.repeat(cells - filled)),
            style,
        ),
        Span::raw(count),
    ]
}

#[cfg(test)]
mod tests {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    use super::*;
    use crate::theme::Depth;

    fn unicode() -> Theme {
        Theme::new(Depth::Ansi16)
    }

    fn ascii() -> Theme {
        Theme::new(Depth::NoColor).with_ascii(true)
    }

    fn text(line: &Line) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    fn drawn(points: &[(i64, f64)], theme: Theme) -> Vec<String> {
        drawn_at(points, 30, theme)
    }

    fn drawn_at(points: &[(i64, f64)], width: u16, theme: Theme) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, 8)).unwrap();
        terminal
            .draw(|frame| chart(frame, frame.area(), points, (0, 1800), theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..8)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    fn braille(cell: char) -> bool {
        ('\u{2801}'..='\u{28ff}').contains(&cell)
    }

    #[test]
    fn a_spark_without_a_value_says_no_data_in_dim_words() {
        let line = spark(&[None, None, None], 10, unicode().accent(), unicode());

        assert_eq!(text(&line), NO_DATA);
        assert_eq!(line.style, unicode().dim());
    }

    #[test]
    fn a_spark_draws_one_bar_per_value_scaled_to_the_largest() {
        let line = spark(
            &[Some(0.0), None, Some(4.0), Some(8.0)],
            4,
            unicode().accent(),
            unicode(),
        );

        assert_eq!(text(&line), "▁ ▄█");
        assert_eq!(line.style, unicode().accent());
    }

    #[test]
    fn a_spark_with_few_samples_ends_its_newest_bar_at_the_right_edge() {
        let three = [Some(2.0), Some(4.0), Some(8.0)];
        let mut late = vec![None; 10];
        late.extend(three);
        late.extend([None; 11]);

        for values in [three.to_vec(), late] {
            let line = spark(&values, 24, unicode().accent(), unicode());

            assert_eq!(text(&line), format!("{}▂▄█", "▁".repeat(21)));
            assert_eq!(line.spans[0].style, unicode().dim());
            assert_eq!(line.style, unicode().accent());
        }
    }

    #[test]
    fn an_ascii_spark_uses_only_ascii_bars() {
        let line = spark(&[Some(0.0), Some(4.0), Some(8.0)], 3, Style::new(), ascii());

        assert_eq!(text(&line), "_-#");
    }

    #[test]
    fn short_numbers_keep_two_figures_and_a_unit() {
        let shown = [0.0, 900.0, 1234.0, 900_000.0, 1_200_000.0, 2.5e9].map(short);

        assert_eq!(shown, ["0", "900", "1.2k", "900k", "1.2M", "2.5G"]);
    }

    #[test]
    fn a_chart_draws_braille_cells_with_the_largest_value_and_the_times() {
        let points: Vec<(i64, f64)> = (0..20)
            .map(|at| (i64::from(at) * 90, f64::from(at) * 1e5))
            .collect();

        let screen = drawn(&points, unicode()).join("\n");

        assert!(screen.chars().any(braille), "{screen}");
        assert!(screen.contains("1.9M"), "{screen}");
        assert!(
            screen.contains("00:00") && screen.contains("00:30"),
            "{screen}"
        );
    }

    #[test]
    fn an_ascii_chart_is_a_tall_ascii_spark_with_its_heights_on_the_left() {
        let points: Vec<(i64, f64)> = (0..20)
            .map(|at| (i64::from(at) * 90, f64::from(at)))
            .collect();

        let screen = drawn(&points, ascii());

        assert!(screen.iter().all(|line| line.is_ascii()), "{screen:?}");
        assert!(screen[0].starts_with("19 "), "{screen:?}");
        assert!(screen[7].starts_with(" 0 "), "{screen:?}");
        assert!(screen.join("").contains('#'), "{screen:?}");
    }

    #[test]
    fn a_chart_with_fewer_than_two_points_says_collecting_data_in_one_line() {
        for points in [vec![], vec![(900, 5.0)]] {
            let screen = drawn(&points, unicode());

            assert_eq!(screen[0].trim_end(), COLLECTING);
            assert!(screen[1..].iter().all(|line| line.trim().is_empty()));
        }
    }

    #[test]
    fn a_chart_has_four_heights_and_three_times_and_no_line_before_its_first_point() {
        let points: Vec<(i64, f64)> = (0..=10)
            .map(|step| (1200 + 60 * step, if step % 2 == 0 { 1.8e6 } else { 0.0 }))
            .collect();

        let screen = drawn_at(&points, 66, unicode());

        let all = screen.join("\n");
        let axis = screen[0].chars().position(|cell| cell == '│').unwrap();
        let labels: Vec<String> = screen
            .iter()
            .filter(|line| line.chars().nth(axis) == Some('│'))
            .map(|line| line.chars().take(axis).collect::<String>())
            .map(|label| label.trim().to_string())
            .filter(|label| !label.is_empty())
            .collect();
        assert_eq!(labels, ["1.8M", "1.2M", "600k", "0"], "{all}");
        for time in ["00:00", "00:15", "00:30"] {
            assert!(all.contains(time), "{time}\n{all}");
        }
        let first = screen
            .iter()
            .filter_map(|line| line.chars().position(braille))
            .min()
            .unwrap();
        let plot = 66 - axis - 1;
        assert!(first > axis + plot * 6 / 10, "{first} {axis}\n{all}");
    }

    #[test]
    fn an_ascii_spark_fills_the_cell_before_its_first_value_with_the_baseline() {
        let line = spark(&[Some(4.0), Some(8.0)], 5, Style::new(), ascii());

        assert_eq!(text(&line), "___-#");
    }

    #[test]
    fn a_bar_is_good_when_full_warning_when_short_and_a_dim_dash_with_nothing_wanted() {
        let full = bar(4, 4, 12, unicode());
        let short = bar(3, 4, 12, unicode());
        let none = bar(0, 0, 12, unicode());
        let ascii_none = bar(0, 0, 12, ascii());

        assert_eq!(text(&Line::from(short.clone())), "██████░░ 3/4");
        assert_eq!(full[0].style, unicode().good());
        assert_eq!(short[0].style, unicode().warning());
        assert_eq!(
            text(&Line::from(none.clone())),
            format!("—{}", " ".repeat(11))
        );
        assert_eq!(none[0].style, unicode().dim());
        assert_eq!(
            text(&Line::from(ascii_none)),
            format!("-{}", " ".repeat(11))
        );
    }

    #[test]
    fn a_steady_zero_draws_the_baseline_and_a_steady_count_a_full_bar() {
        let zero = spark(&[Some(0.0); 3], 3, Style::new(), unicode());
        let one = spark(&[Some(1.0); 3], 3, Style::new(), unicode());

        assert_eq!(text(&zero), "▁▁▁");
        assert_eq!(text(&one), "███");
    }
}
