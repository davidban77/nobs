use std::num::NonZeroU16;
use std::rc::Rc;
use std::time::Instant;

use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::symbols::line;
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Cell, Clear, HighlightSpacing, Padding, Paragraph, Row, Scrollbar,
    ScrollbarOrientation, ScrollbarState, Table, TableState, Wrap,
};
use ratatui::Frame;
use tui_term::widget::{Cursor as TermCursor, PseudoTerminal};

use nobs_core::alertmanager::Alert;
use nobs_core::count::counted;
use nobs_core::environment::{Backend, Host};
use nobs_core::locate::{Located, Nodes};
use nobs_core::names;
use nobs_core::project::Rendered;
use nobs_core::sot::Session;
use nobs_core::status::{row, targets, without_login, Service, SERVICES};
use nobs_core::time;

use crate::actions::Target;
use crate::book::NodeRow;
use crate::devices;
use crate::graph::{bar, chart, dash, short, spark, NO_DATA};
use crate::history::{window_start, Key, Series};
use crate::keymap::{self, Group, Hint, Place};
use crate::run::End;
use crate::shell::{
    absent, held, kind_text, major_minor, Agreement, Cursor, FlapForm, Focus, Held, IntendedView,
    LoginEntry, MarkedBox, Model, Reach, Run, RunMeasure, RunState, SetMark, StackKind, StackState,
    Tab, Workbench, EXTERNAL, NO_BREAK, OBSERVABILITY_TABS, RUNNING,
};
use crate::theme::{fitting, state, text_width, Emoji, Mark, Role, Theme};
use crate::view;

const WIDE: u16 = 100;
const LEFT_NARROW: u16 = 23;
const RIGHT_LEAST: u16 = 50;
const LEFT_DEVICES: u16 = 42;
const HALVES: u16 = 80;
const TOO_SMALL: &str = "terminal too small: needs 60 columns and 15 rows";
const CONFIG_HINT: &str = "press g to get the running config";
const INTENDED_HINT: &str = "press g to compare with the device";
const INTENDED_ERROR: &str = "intended: error";
const TERMINAL_HINT: &str = "press t to open a shell on";
const STATE_WIDTH: usize = 9;
const MARK_WIDTH: usize = 2;
const CUT_STATE_LEAST: usize = 4;
const GROW_SPARE: usize = 4;
const PANE_LEAST: u16 = 3;
const TAB_GAP_LEAST: u16 = 9;
const TERMINAL_LEAST: u16 = 2;
const NODES_LEAST: u16 = 4;
const ALERTS_LEAST: u16 = 2;
const ENTRY_LEAST: u16 = 6;
const BORDERS: u16 = 2;
const PANELS_WIDE: u16 = 80;
const PANELS_TALL: u16 = 24;
const PANEL_HEIGHT: u16 = 4;
const GRAPH_LEAST: u16 = 7;
const GRAPH_MOST: u16 = 8;
const MARK_SPARE: usize = 3;
const CUT_FILTER_LEAST: usize = 2;
const LAST_WIDTH: usize = 6;
const SPARK_WIDTH: usize = 24;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Holder {
    Question,
    Chooser,
    Keys,
    Menu,
    Entry,
    Services,
    Chapters,
    Nodes,
    Overview,
    Pane,
    Devices,
    Sonda(view::Part),
    Run,
    Alerts,
}

fn holder(model: &Model) -> Holder {
    if open_box(model).is_some() {
        return Holder::Question;
    }
    holder_behind(model)
}

fn holder_behind(model: &Model) -> Holder {
    if model.help() {
        return Holder::Keys;
    }
    if model.menu().is_some() {
        return Holder::Menu;
    }
    if model.chooser() {
        return Holder::Chooser;
    }
    match (model.workbench(), model.focus()) {
        (_, Focus::Run) => Holder::Run,
        (Workbench::Services, Focus::List) => Holder::Services,
        (Workbench::Services, Focus::Tabs) if model.tab() == Tab::Sonda => {
            Holder::Sonda(view::Part::Scenarios)
        }
        (Workbench::Services, Focus::Tabs) => Holder::Pane,
        (Workbench::Services, Focus::Lines) => Holder::Sonda(view::Part::Details),
        (Workbench::Devices, Focus::Tabs)
            if model.tab() == Tab::Timeline && model.popup_entry().is_some() =>
        {
            Holder::Entry
        }
        (Workbench::Devices, Focus::Tabs) => Holder::Pane,
        (Workbench::Devices, _) => Holder::Devices,
        (Workbench::Lab, Focus::List) => Holder::Chapters,
        (Workbench::Lab, Focus::Tabs) => Holder::Nodes,
        (Workbench::Lab, Focus::Lines) => Holder::Overview,
        (Workbench::Observability, _) => Holder::Alerts,
    }
}

pub(crate) fn edge(theme: Theme, focused: bool) -> Style {
    if focused {
        theme.focused_border()
    } else {
        theme.border()
    }
}

pub(crate) fn framed(theme: Theme, focused: bool) -> Block<'static> {
    let title = if focused {
        theme.focused_title()
    } else {
        theme.title()
    };
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(edge(theme, focused))
        .title_style(title)
}

fn boxed(model: &Model, which: Holder) -> Block<'static> {
    framed(model.theme(), holder(model) == which)
}

fn clear(frame: &mut Frame, area: Rect, theme: Theme) {
    frame.render_widget(Clear, area);
    frame.buffer_mut().set_style(area, theme.base());
}

fn centred(area: Rect, width: u16, height: u16) -> Rect {
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

pub fn draw(frame: &mut Frame, model: &Model) {
    let area = frame.area();
    let theme = model.theme();
    frame.buffer_mut().set_style(area, theme.base());
    if model.too_small() {
        too_small(frame, area, theme);
        return;
    }
    let (keys, [header_row, switcher_row, error_row, body, bottom, key_row]) = regions(model, area);
    header(frame, header_row, model);
    let mut links = Vec::new();
    switcher(frame, switcher_row, model, &mut links);
    if let Some((source, text, at)) = model.error() {
        let age = format!("  {}s ago", seconds(model, at));
        let head = format!(" {source}: ");
        let room =
            usize::from(error_row.width).saturating_sub(text_width(&head) + age.chars().count());
        let line = format!("{head}{}{age}", cut_words(text, room, Keep::End));
        frame.render_widget(Paragraph::new(line).style(theme.bad()), error_row);
    }
    workbench(frame, body, model, &mut links);
    match bottom.height {
        0 => {}
        1 => run_line(frame, bottom, model),
        _ => run_pane(frame, bottom, model),
    }
    frame.render_widget(Paragraph::new(keys), key_row);
    let both = body.union(bottom);
    if model.help() {
        help(frame, both, model);
    }
    if let Some(row) = model.menu() {
        let area = if bottom.height > 1 { both } else { body };
        action_menu(frame, area, model, row);
    }
    if let Some(open) = open_box(model) {
        draw_open_box(frame, both, model, open);
    }
    for (x, y, text, url) in links {
        if stands(frame.buffer_mut(), x, y, &text) {
            link(frame.buffer_mut(), x, y, &text, &url);
        }
    }
}

fn regions(model: &Model, area: Rect) -> (Vec<Line<'static>>, [Rect; 6]) {
    let keys = key_lines(model, usize::from(area.width));
    let key_height = u16::try_from(keys.len()).unwrap_or(u16::MAX);
    let [header_row, switcher_row, error_row, middle, key_row] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(u16::from(model.error().is_some())),
        Constraint::Min(0),
        Constraint::Length(key_height),
    ])
    .areas(area);
    let least = workbench_least(model);
    let run_line = middle.height.saturating_sub(least).min(1);
    let bottom_height = if model.chooser() {
        u16::from(model.run().is_some())
    } else if model.run_pane() {
        let width = usize::from(middle.width.saturating_sub(2));
        let grown = (model.focus() == Focus::Run).then(|| run_all_rows(model, width).len());
        let pane = pane_height(model.run(), width, middle.height, least, grown);
        if pane < PANE_LEAST {
            run_line
        } else {
            pane
        }
    } else {
        run_line
    };
    let [body, bottom] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(bottom_height)]).areas(middle);
    (
        keys,
        [header_row, switcher_row, error_row, body, bottom, key_row],
    )
}

fn pane_height(
    run: Option<&Run>,
    width: usize,
    middle: u16,
    least: u16,
    grown: Option<usize>,
) -> u16 {
    let rows = |count: usize| u16::try_from(count + 2).unwrap_or(u16::MAX);
    let command = run.map_or(0, |run| command_rows(run, width).len());
    let last = run
        .and_then(|run| run.lines.last())
        .map_or(0, |line| wrapped(line, width).len());
    let needed = rows(command + last);
    let essential = rows(last);
    let third = middle.saturating_sub(1) / 3 + 1;
    let ungrown = third
        .max(needed.min(middle / 2))
        .max(essential)
        .min(middle.saturating_sub(least));
    let Some(all) = grown else {
        return ungrown;
    };
    let height = ungrown.max(rows(all).min(middle));
    if middle - height < least {
        middle
    } else {
        height
    }
}

pub(crate) fn run_view(model: &Model, area: Rect) -> Option<RunMeasure> {
    if model.too_small() {
        return None;
    }
    let (_, [_, _, _, _, bottom, _]) = regions(model, area);
    if bottom.height < 2 {
        return None;
    }
    let inner = Block::bordered().inner(bottom);
    let width = usize::from(inner.width);
    let total = run_all_rows(model, width).len();
    Some(RunMeasure {
        overflow: total.saturating_sub(usize::from(inner.height)),
        cut_rows: model
            .run_cut()
            .iter()
            .map(|line| wrapped(line, width).len())
            .sum(),
    })
}

pub(crate) fn terminal_size(model: &Model, area: Rect) -> (u16, u16) {
    let (_, [_, _, _, body, _, _]) = regions(model, area);
    let [_, inside] = tab_content(body);
    (
        inside.height.max(TERMINAL_LEAST),
        inside.width.max(TERMINAL_LEAST),
    )
}

pub(crate) fn shown_rows(model: &Model, area: Rect) -> usize {
    let (_, [_, _, _, body, bottom, _]) = regions(model, area);
    let inside = |area: Rect| usize::from(Block::bordered().inner(area).height);
    match holder(model) {
        Holder::Chooser => table_room(Block::bordered().inner(chooser_layout(model, body).0)),
        Holder::Keys => usize::from(help_layout(model, body.union(bottom)).room),
        Holder::Question | Holder::Menu => 1,
        Holder::Entry => inside(popup_area(device_content(model, body))),
        Holder::Services => table_room(Block::bordered().inner(service_panes(model, body)[0])),
        Holder::Chapters => inside(lab_panes(model, device_panes(model, body)[0])[1]),
        Holder::Nodes => {
            let [nodes, _] = lab_panes(model, device_panes(model, body)[0]);
            table_room(Block::bordered().inner(nodes))
        }
        Holder::Overview => usize::from(device_content(model, body).height),
        Holder::Pane => {
            let services = model.workbench() == Workbench::Services;
            let content = if services {
                service_content(model, body)
            } else {
                device_content(model, body)
            };
            match model.tab() {
                Tab::Overview if services => table_room(content),
                Tab::Overview | Tab::Logs => usize::from(content.height),
                Tab::Timeline => table_room(timeline_layout(model, content).1[1]),
                Tab::Interfaces => table_room(table_and_footer(content)[0]),
                Tab::Config => usize::from(config_layout(model, content)[2].height),
                Tab::Terminal => usize::from(terminal_size(model, area).0),
                Tab::Sonda | Tab::Alerts | Tab::Metrics => 0,
            }
        }
        Holder::Devices => {
            let [list, _, alerts] =
                list_and_box(Block::bordered().inner(device_panes(model, body)[0]));
            match model.cursor() {
                Cursor::Device(_) => table_room(list),
                Cursor::Alert(_) => usize::from(alerts.height),
            }
        }
        Holder::Sonda(part) => view::shown_rows(service_content(model, body), part),
        Holder::Run => inside(bottom),
        Holder::Alerts => {
            let inner = Block::bordered().inner(observability_parts(area, body)[1]);
            match model.tab() {
                Tab::Logs => usize::from(header_and_rows(inner)[1].height),
                Tab::Metrics => table_room(metrics_parts(model, inner)[0]),
                _ if model.selected_alert().is_some() => table_room(list_and_box(inner)[0]),
                _ => table_room(inner),
            }
        }
    }
}

fn workbench_least(model: &Model) -> u16 {
    let list = match model.workbench() {
        Workbench::Devices => BORDERS + 3 + ALERTS_LEAST,
        Workbench::Observability => 1 + BORDERS + 3 + ALERTS_LEAST,
        Workbench::Services => BORDERS + 1,
        Workbench::Lab => NODES_LEAST + BORDERS + 1,
    };
    let tab_rows = match (model.workbench(), model.tab()) {
        (Workbench::Lab, _) => 1,
        (Workbench::Devices, Tab::Timeline) if model.popup() => ENTRY_LEAST,
        (Workbench::Services, Tab::Overview) | (_, Tab::Timeline | Tab::Config) => 2,
        (_, Tab::Overview | Tab::Logs | Tab::Alerts | Tab::Metrics | Tab::Terminal) => 1,
        (_, Tab::Interfaces) => 3,
        (_, Tab::Sonda) => 6,
    };
    list.max(BORDERS + 1 + tab_rows)
}

fn too_small(frame: &mut Frame, area: Rect, theme: Theme) {
    clear(frame, area, theme);
    let row = Rect::new(area.x, area.y + area.height / 2, area.width, 1).intersection(area);
    frame.render_widget(Paragraph::new(Line::from(TOO_SMALL).centered()), row);
}

fn seconds(model: &Model, at: Instant) -> u64 {
    model.now().saturating_duration_since(at).as_secs()
}

fn right(frame: &mut Frame, area: Rect, line: Line<'_>, margin: u16) {
    let width = u16::try_from(line.width())
        .unwrap_or(u16::MAX)
        .min(area.width.saturating_sub(margin));
    let x = area.right().saturating_sub(margin + width);
    frame.render_widget(Paragraph::new(line), Rect::new(x, area.y, width, 1));
}

fn mark_text(mark: &SetMark, room: usize) -> String {
    let window = mark.window.as_deref().unwrap_or_default();
    let Some(filter) = &mark.filter else {
        return window.to_string();
    };
    let gap = if window.is_empty() { "" } else { "  " };
    let end = format!("{gap}{window}");
    if let Some(count) = &mark.count {
        let whole = format!("{filter} {count}{end}");
        if text_width(&whole) <= room {
            return whole;
        }
    }
    let left = room.saturating_sub(text_width(&end)).max(CUT_FILTER_LEAST);
    format!(
        "{}{end}",
        fitted(vec![(filter.clone(), Style::new())], left)
    )
}

fn marked_box(
    frame: &mut Frame,
    area: Rect,
    block: Block,
    title: impl Into<Line<'static>>,
    mark: &SetMark,
) {
    let title = title.into();
    let least = text_width(&mark_text(mark, 0));
    if least == 0 {
        frame.render_widget(block.title_top(title), area);
        return;
    }
    let free = usize::from(area.width.saturating_sub(BORDERS)).saturating_sub(MARK_SPARE);
    let title = cut_line(title, free.saturating_sub(least));
    let text = mark_text(mark, free.saturating_sub(title.width()));
    frame.render_widget(block.title_top(title), area);
    right(frame, area, Line::from(format!(" {text} ")), 1);
}

pub(crate) const OPENS_WIDTH: usize = 2;

pub(crate) fn open_marks(
    frame: &mut Frame,
    rows: Rect,
    first: usize,
    opens: impl IntoIterator<Item = bool>,
    theme: Theme,
) {
    if usize::from(rows.width) < OPENS_WIDTH {
        return;
    }
    let x = rows.right() - 1;
    let mark = Span::styled(theme.glyph(Mark::Step), theme.dim());
    for (y, opens) in (rows.y..rows.bottom()).zip(opens.into_iter().skip(first)) {
        if opens {
            frame.render_widget(Paragraph::new(mark.clone()), Rect::new(x, y, 1, 1));
        }
    }
}

pub(crate) fn fit(text: &str, width: usize) -> String {
    let size = text_width(text);
    if size <= width {
        return format!("{text}{}", " ".repeat(width - size));
    }
    let kept = fitting(text, width.saturating_sub(1));
    let room = width.saturating_sub(text_width(kept) + 1);
    format!("{kept}…{}", " ".repeat(room))
}

pub(crate) fn widest<const N: usize, S: AsRef<str>>(
    titles: [&str; N],
    rows: &[[S; N]],
) -> [usize; N] {
    let mut widths = titles.map(text_width);
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(text_width(cell.as_ref()));
        }
    }
    widths
}

pub(crate) fn wrapped(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut row = String::new();
    let words = text.split(' ').flat_map(|piece| {
        let whole = text_width(piece) <= width;
        piece.split(move |letter| letter == NO_BREAK && !whole)
    });
    for (index, word) in words.enumerate() {
        let gap = if index == 0 { "" } else { " " };
        let used = text_width(&row) + gap.len();
        let length = text_width(word);
        if used + length <= width {
            row.push_str(gap);
            row.push_str(word);
            continue;
        }
        let mut rest = word;
        if length > width && used < width {
            row.push_str(gap);
            let head = fitting(rest, width - used);
            row.push_str(head);
            rest = &rest[head.len()..];
        }
        if !row.is_empty() {
            rows.push(std::mem::take(&mut row));
        }
        let mut pieces = Vec::new();
        while let Some(first) = rest.chars().next() {
            let head = match fitting(rest, width) {
                "" => &rest[..first.len_utf8()],
                head => head,
            };
            pieces.push(head.to_string());
            rest = &rest[head.len()..];
        }
        row = pieces.pop().unwrap_or_default();
        rows.extend(pieces);
    }
    rows.push(row);
    rows.iter().map(|row| row.replace(NO_BREAK, " ")).collect()
}

#[derive(Clone, Copy)]
pub(crate) enum Keep {
    Start,
    End,
}

pub(crate) fn cut_words(text: &str, width: usize, keep: Keep) -> String {
    let words: Vec<&str> = text.split(' ').collect();
    cut_whole(&words, " ", width, keep).replace(NO_BREAK, " ")
}

fn cut_whole(pieces: &[&str], gap: &str, width: usize, keep: Keep) -> String {
    let text = pieces.join(gap);
    if text_width(&text) <= width {
        return text;
    }
    let shown = |count: usize| match keep {
        Keep::Start => format!("{} …", pieces[..count].join(gap)),
        Keep::End => format!("… {}", pieces[pieces.len() - count..].join(gap)),
    };
    (1..pieces.len())
        .rev()
        .map(shown)
        .find(|cut| text_width(cut) <= width)
        .unwrap_or_else(|| "…".chars().take(width).collect())
}

fn row_style(line: Line<'static>, width: u16, style: Style) -> Line<'static> {
    let padding = usize::from(width).saturating_sub(line.width());
    let mut spans = line.spans;
    spans.push(Span::raw(" ".repeat(padding)));
    Line::from(spans).style(style)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Cramped {
    #[default]
    Stays,
    Leaves(u8),
    Narrows,
}

#[derive(Clone, Default)]
pub(crate) struct Column {
    pub(crate) title: String,
    pub(crate) width: usize,
    pub(crate) least: usize,
    pub(crate) grow: bool,
    pub(crate) right: bool,
    pub(crate) cramped: Cramped,
}

pub(crate) fn column(title: impl Into<String>, width: usize) -> Column {
    Column {
        title: title.into(),
        width,
        ..Column::default()
    }
}

#[derive(Default)]
pub(crate) struct TableRow {
    pub(crate) cells: Vec<Line<'static>>,
    pub(crate) style: Option<Style>,
    pub(crate) failed: bool,
    pub(crate) opens: bool,
}

pub(crate) fn table_row(cells: Vec<Line<'static>>) -> TableRow {
    TableRow {
        cells,
        ..TableRow::default()
    }
}

pub(crate) const GUTTER: usize = 2;

fn fixed_width(columns: &[Column], gap: usize) -> usize {
    columns
        .iter()
        .filter(|column| !column.grow)
        .map(|column| column.width + gap)
        .sum()
}

fn roomy_width(columns: &[Column], opens: usize) -> usize {
    let least = columns
        .iter()
        .filter(|column| column.grow)
        .map(|column| column.width)
        .sum::<usize>();
    fixed_width(columns, 2) + least + GUTTER + opens
}

fn opens_width(rows: &[TableRow]) -> usize {
    if rows.iter().any(|row| row.opens) {
        OPENS_WIDTH
    } else {
        0
    }
}

fn column_gap(columns: &[Column], opens: usize, width: usize) -> usize {
    if roomy_width(columns, opens) <= width {
        2
    } else {
        1
    }
}

fn grow_room(columns: &[Column], opens: usize, width: usize) -> usize {
    let gap = column_gap(columns, opens, width);
    width.saturating_sub(gap + opens + fixed_width(columns, gap))
}

fn kept_widths(columns: &[Column], rows: &[TableRow], width: usize) -> Vec<Option<usize>> {
    let name = rows
        .iter()
        .flat_map(|row| row.cells.iter().zip(columns))
        .filter(|(_, column)| column.grow)
        .map(|(cell, column)| cell.width().max(column.least))
        .max()
        .unwrap_or(0);
    let room = width.saturating_sub(1 + opens_width(rows));
    let mut kept: Vec<Option<usize>> = columns.iter().map(|column| Some(column.width)).collect();
    let missing = |kept: &[Option<usize>]| {
        let fixed: usize = columns
            .iter()
            .zip(kept)
            .filter(|(column, _)| !column.grow)
            .filter_map(|(_, width)| width.map(|width| width + 1))
            .sum();
        (name + fixed).saturating_sub(room)
    };
    let mut leaving: Vec<(u8, usize)> = columns
        .iter()
        .enumerate()
        .filter_map(|(index, column)| match column.cramped {
            Cramped::Leaves(order) => Some((order, index)),
            Cramped::Stays | Cramped::Narrows => None,
        })
        .collect();
    leaving.sort_unstable();
    for (_, index) in leaving {
        if missing(&kept) == 0 {
            return kept;
        }
        kept[index] = None;
    }
    let missing = missing(&kept);
    if missing > 0 {
        for (column, width) in columns.iter().zip(&mut kept) {
            if column.cramped == Cramped::Narrows {
                *width = width
                    .map(|width| width.saturating_sub(missing))
                    .map(|left| if left < CUT_STATE_LEAST { 1 } else { left });
            }
        }
    }
    kept
}

fn cut_line(line: Line<'static>, width: usize) -> Line<'static> {
    let parts = line_spans(line)
        .into_iter()
        .map(|span| (span.content.into_owned(), span.style))
        .collect();
    fitted(parts, width)
}

fn with_word(name: Line<'static>, word: Line<'static>, width: usize) -> Line<'static> {
    let over = (name.width() + 1 + word.width()).saturating_sub(width);
    let mut line = name;
    if let Some(name) = line.spans.last_mut() {
        let room = name.width().saturating_sub(over);
        name.content = cut_middle(&name.content, room).into();
    }
    let gap = width.saturating_sub(line.width() + word.width());
    line.spans.push(Span::raw(" ".repeat(gap)));
    line.spans.extend(line_spans(word));
    line
}

pub(crate) fn table(
    frame: &mut Frame,
    area: Rect,
    columns: &[Column],
    rows: Vec<TableRow>,
    at: usize,
    selected: bool,
    theme: Theme,
) -> usize {
    let headed = columns.iter().any(|column| !column.title.is_empty());
    let body = if headed {
        header_and_rows(area)[1]
    } else {
        area
    };
    let first = first_row(at, usize::from(body.height));
    let opens = opens_width(&rows);
    let kept = kept_widths(columns, &rows, usize::from(area.width));
    let columns: Vec<Column> = columns
        .iter()
        .zip(&kept)
        .filter_map(|(column, width)| {
            width.map(|width| Column {
                width,
                ..column.clone()
            })
        })
        .collect();
    let mut rows = rows;
    for row in &mut rows {
        let mut kept = kept.iter();
        row.cells
            .retain(|_| kept.next().is_some_and(Option::is_some));
    }
    let gap = column_gap(&columns, opens, usize::from(area.width));
    let free = grow_room(&columns, opens, usize::from(area.width));
    let grown: Vec<usize> = columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let widest = rows
                .iter()
                .filter_map(|row| row.cells.get(index))
                .map(Line::width)
                .chain([column.width, column.title.chars().count()])
                .max()
                .unwrap_or(0);
            free.min(widest)
        })
        .collect();
    let widths: Vec<usize> = columns
        .iter()
        .zip(&grown)
        .map(|(column, width)| if column.grow { *width } else { column.width })
        .collect();
    let cell = |line: Line<'static>, column: &Column, width: usize| {
        let cut = column.cramped == Cramped::Narrows && width >= CUT_STATE_LEAST;
        let line = if column.grow || cut {
            cut_line(line, width)
        } else {
            line
        };
        Cell::from(if column.right {
            line.right_aligned()
        } else {
            line
        })
    };
    let marks: Vec<(bool, bool)> = rows.iter().map(|row| (row.failed, row.opens)).collect();
    let body_rows = rows.into_iter().enumerate().map(|(index, row)| {
        let cells = row
            .cells
            .into_iter()
            .zip(columns.iter().zip(&widths))
            .map(|(line, (column, width))| cell(line, column, *width));
        let style = row.style.unwrap_or_default();
        Row::new(cells).style(if selected && index == at {
            style.patch(theme.selected_row())
        } else {
            style
        })
    });
    let constraints = widths
        .iter()
        .map(|width| Constraint::Length(u16::try_from(*width).unwrap_or(u16::MAX)));
    let bar = Line::from(vec![
        Span::styled(theme.glyph(Mark::Bar), theme.accent()),
        Span::raw(" ".repeat(gap - 1)),
    ]);
    let mut widget = Table::new(body_rows, constraints)
        .column_spacing(u16::try_from(gap).unwrap_or(1))
        .highlight_spacing(HighlightSpacing::Always)
        .highlight_symbol(bar);
    if headed {
        let titles = columns.iter().zip(&widths).map(|(column, width)| {
            let title = cut_line(Line::from(column.title.clone()), *width);
            cell(title, column, *width)
        });
        widget = widget.header(Row::new(titles).style(theme.table_header()));
    }
    let mut state = TableState::default()
        .with_selected(selected.then_some(at))
        .with_offset(first);
    frame.render_stateful_widget(widget, area, &mut state);
    let buffer = frame.buffer_mut();
    for (y, _) in (body.y..body.bottom())
        .zip(marks.iter().skip(first))
        .filter(|(_, (failed, _))| *failed)
    {
        buffer[(body.x, y)].set_symbol(theme.glyph(Mark::Failed));
    }
    open_marks(
        frame,
        body,
        first,
        marks.iter().map(|(_, opens)| *opens),
        theme,
    );
    scrollbar(frame, body, first, marks.len(), theme);
    first
}

pub(crate) fn scrollbar(frame: &mut Frame, rows: Rect, first: usize, total: usize, theme: Theme) {
    let room = usize::from(rows.height);
    let edge = Rect {
        x: rows.right(),
        width: 1,
        ..rows
    };
    if total <= room || edge.intersection(frame.area()) != edge {
        return;
    }
    let bar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .track_symbol(None)
        .thumb_symbol(theme.glyph(Mark::Thumb))
        .thumb_style(theme.accent());
    let mut state = ScrollbarState::new(total - room + 1)
        .position(first)
        .viewport_content_length(room);
    frame.render_stateful_widget(bar, edge, &mut state);
}

fn header(frame: &mut Frame, area: Rect, model: &Model) {
    let (left, right_side) = header_parts(model, usize::from(area.width));
    frame.render_widget(Paragraph::new(left), area);
    right(frame, area, right_side, 1);
}

const HEADER_DROPS: usize = 5;

fn header_parts(model: &Model, width: usize) -> (Line<'static>, Line<'static>) {
    let used = |(left, right): &(Line, Line)| left.width() + 1 + right.width() + 1;
    if let Some(parts) = (0..=HEADER_DROPS)
        .map(|dropped| header_spans(model, dropped, None))
        .find(|parts| used(parts) <= width)
    {
        return parts;
    }
    let room = (width + 1).saturating_sub(used(&header_spans(model, HEADER_DROPS, Some(0))));
    header_spans(model, HEADER_DROPS, Some(room))
}

fn header_spans(
    model: &Model,
    dropped: usize,
    name_room: Option<usize>,
) -> (Line<'static>, Line<'static>) {
    let theme = model.theme();
    let (label, name) = model.place();
    let name = match name_room {
        Some(room) if text_width(&name) > room => fit(&name, room),
        _ => name,
    };
    let mut left = vec![Span::styled(" nobs ", theme.filled()), Span::raw(" ")];
    let label_style = theme.dim().patch(theme.block());
    let name_style = theme.title().patch(theme.block());
    if name.is_empty() {
        left.push(Span::styled(format!(" {label} "), label_style));
    } else if dropped >= 4 {
        left.push(Span::styled(format!(" {name} "), name_style));
    } else {
        left.push(Span::styled(format!(" {label}"), label_style));
        left.push(Span::styled(format!(" {name} "), name_style));
    }
    if model.chooser() {
        return (Line::from(left), Line::from(model.clock().to_string()));
    }
    let firing = firing_count(model);
    for (key, workbench) in workbench_keys(model) {
        let open = workbench == model.workbench();
        let style = if open {
            theme.open_workbench()
        } else {
            theme.block()
        };
        let title = if dropped >= 5 && !open {
            String::new()
        } else {
            format!(" {}", workbench.title(dropped < 1))
        };
        left.push(Span::raw(" "));
        left.push(Span::styled(format!(" {key}{title}"), style));
        if workbench == Workbench::Observability && firing > 0 {
            let mark = state("firing");
            left.push(Span::styled(
                format!(" {}{firing}", theme.glyph(mark.mark)),
                style.patch(theme.role(mark.role)),
            ));
        }
        left.push(Span::styled(" ", style));
    }
    let mut right_side = health_spans(&health_words(model), dropped >= 2, theme);
    if dropped < 3 {
        right_side.push(Span::raw(format!(" {}", model.clock())));
    }
    (Line::from(left), Line::from(right_side))
}

fn firing_count(model: &Model) -> usize {
    if !alerts_answer(model) {
        return 0;
    }
    model
        .alerts()
        .iter()
        .filter(|alert| alert.state_word() == "firing")
        .count()
}

fn health_words(model: &Model) -> [(&'static str, String); 3] {
    [
        (
            "metrics",
            answer_cell(model.reach(Service::Metrics), model.metrics_ok(), "ok"),
        ),
        ("logs", cell(model.reach(Service::Logs), "ok").to_string()),
        ("alerts", alerts_cell(model, "ok")),
    ]
}

fn health_spans(words: &[(&str, String)], short: bool, theme: Theme) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for (index, (label, word)) in words.iter().enumerate() {
        let label = if short {
            label.chars().take(1).collect()
        } else {
            format!("{label} ")
        };
        let gap = if index == 0 { "" } else { " " };
        let state = state(word);
        let glyph = theme.glyph(state.mark);
        let shown = match (state.role, short) {
            (Role::Good, _) => glyph.to_string(),
            (_, true) => format!("{glyph}{word}"),
            (_, false) => format!("{glyph} {word}"),
        };
        spans.push(Span::styled(format!("{gap}{label}"), theme.dim()));
        spans.push(Span::styled(shown, theme.role(state.role)));
    }
    spans
}

const TRAIL_GAP: &str = "  ·  ";
const PIECE_GAP: &str = " · ";

fn switcher(frame: &mut Frame, area: Rect, model: &Model, links: &mut Vec<Link>) {
    if model.chooser() {
        let text = match held(model.stacks()) {
            Held::OnlyRefused if !model.chooser_reopened() => {
                " no nobs.toml here can be read: choose a row, or q to quit"
            }
            Held::NoEnvironment if !model.chooser_reopened() => {
                " no environment in this folder: choose one, or q to quit"
            }
            _ => " choose an environment, or q to quit",
        };
        frame.render_widget(Paragraph::new(text), area);
        return;
    }
    let keys = hints_line(&keymap::SWITCHER, model.theme());
    let room = usize::from(area.width).saturating_sub(keys.width() + 4);
    let path = trail(model);
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    let step = format!(" {} ", model.theme().glyph(Mark::Step));
    let path = cut_whole(&path, &step, room, Keep::End);
    let room = room.saturating_sub(text_width(&path) + TRAIL_GAP.chars().count());
    let pieces = behind(model);
    let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
    let rest = cut_whole(&pieces, PIECE_GAP, room, Keep::Start);
    let (head, rest) = if rest.is_empty() || rest.starts_with('…') {
        (format!(" {path}"), String::new())
    } else {
        (format!(" {path}{TRAIL_GAP}"), rest)
    };
    frame.render_widget(
        Paragraph::new(Line::styled(format!("{head}{rest}"), model.theme().dim())),
        area,
    );
    right(frame, area, keys, 1);
    let mut at = 0;
    for (piece, &service) in pieces.iter().zip(systems_behind(model)) {
        let whole = rest.get(at..).is_some_and(|left| left.starts_with(piece));
        if whole && model.reach(service) != Reach::NotInLab {
            let name = piece.split(' ').next().unwrap_or_default();
            let before = text_width(&head) + text_width(&rest[..at]);
            let x = area.x + u16::try_from(before).unwrap_or(u16::MAX);
            if let Some(url) = address_of(model, service) {
                underlined_link(frame, (x, area.y), name, url, model, links);
            }
        }
        at += piece.len() + PIECE_GAP.len();
    }
}

fn systems_behind(model: &Model) -> &'static [Service] {
    match model.workbench() {
        Workbench::Devices if model.sot() == "infrahub" => &[Service::Sot],
        Workbench::Observability => &[Service::Metrics, Service::Logs, Service::Alerts],
        _ => &[],
    }
}

fn address_of(model: &Model, service: Service) -> Option<String> {
    targets(model.urls())
        .into_iter()
        .find(|target| target.service == service)
        .map(|target| without_login(&target.base))
}

fn trail(model: &Model) -> Vec<String> {
    if model.chooser() {
        return Vec::new();
    }
    let mut path = vec![model.place().1, model.workbench().title(true).to_string()];
    let inside = model.focus() != Focus::List;
    match (model.workbench(), model.focus()) {
        (_, Focus::Run) => path.push("run".to_string()),
        (Workbench::Devices, _) if inside => {
            path.extend(model.selected_device().map(|device| device.name.clone()));
            path.push(model.tab().title(true).to_string());
            if model.popup() {
                path.push("entry".to_string());
            }
        }
        (Workbench::Devices, _) => path.extend(match model.drawn_cursor() {
            Some(Cursor::Device(index)) => Some(model.devices()[index].name.clone()),
            Some(Cursor::Alert(at)) => {
                Some(label(&model.shown_alerts()[at], "alertname").to_string())
            }
            None => None,
        }),
        (Workbench::Services, focus) => {
            path.extend(
                model
                    .services()
                    .get(model.selected_service())
                    .map(|service| service.name.clone()),
            );
            if inside {
                path.push(model.tab().title(true).to_string());
            }
            if focus == Focus::Lines {
                path.push("details".to_string());
            }
        }
        (Workbench::Lab, focus) => {
            path.extend(
                model
                    .selected_chapter()
                    .map(|index| model.stacks()[index].name.clone()),
            );
            match focus {
                Focus::Tabs => path.extend(
                    model
                        .nodes()
                        .get(model.node_row())
                        .map(|node| node.name.clone()),
                ),
                Focus::Lines => path.push("overview".to_string()),
                _ => {}
            }
        }
        (Workbench::Observability, _) => path.push(model.tab().title(true).to_string()),
    }
    path.retain(|piece| !piece.is_empty());
    path
}

fn behind(model: &Model) -> Vec<String> {
    let environment = model.environment();
    match model.workbench() {
        Workbench::Devices => {
            let mut system = match model.sot_backend() {
                Some(Backend::File { path }) => Some(format!("file {}", path.display())),
                Some(Backend::NoFile) => Some("no file".to_string()),
                _ if model.sot() == "infrahub" => Some(capitalised(&model.sot())),
                _ => None,
            };
            if let Some(version) =
                environment.and_then(|environment| environment.sot.version.as_ref())
            {
                system = system.map(|system| format!("{system} {}", major_minor(version)));
            }
            let mut pieces: Vec<String> = system.into_iter().collect();
            pieces.push(counted(model.devices().len(), "device"));
            pieces
        }
        Workbench::Services => {
            let mut pieces = vec!["services".to_string()];
            if let Some(environment) = environment {
                pieces.push(match environment.services.host {
                    Host::Compose { .. } => "compose".to_string(),
                    Host::External => "external".to_string(),
                });
            }
            pieces.extend(up_count(model));
            pieces
        }
        Workbench::Observability => {
            let Some(environment) = environment else {
                return Vec::new();
            };
            let observability = &environment.observability;
            systems_behind(model)
                .iter()
                .map(|&service| {
                    let system = match service {
                        Service::Logs => &observability.logs,
                        Service::Alerts => &observability.alerts,
                        _ => &observability.metrics,
                    };
                    let shown = capitalised(&system.backend);
                    match model.version(service).or(system.version.as_deref()) {
                        Some(version) => format!("{shown} {}", major_minor(version)),
                        None => shown,
                    }
                })
                .collect()
        }
        Workbench::Lab => vec!["topology".to_string(), topology_text(model)],
    }
}

fn capitalised(name: &str) -> String {
    let mut letters = name.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

fn topology_text(model: &Model) -> String {
    model
        .located()
        .zip(model.topology())
        .map_or("—".to_string(), |(lab, path)| {
            path.strip_prefix(&lab.dir)
                .unwrap_or(path)
                .display()
                .to_string()
        })
}

fn workbench_keys(model: &Model) -> impl Iterator<Item = (usize, Workbench)> {
    (1..).zip(model.workbenches())
}

fn switch_keys(model: &Model) -> String {
    workbench_keys(model)
        .map(|(key, _)| key.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

fn workbench(frame: &mut Frame, area: Rect, model: &Model, links: &mut Vec<Link>) {
    if model.chooser() {
        chooser(frame, area, model, links);
        return;
    }
    match model.workbench() {
        Workbench::Devices => devices(frame, area, model),
        Workbench::Lab => lab(frame, area, model),
        Workbench::Services => services(frame, area, model, links),
        Workbench::Observability => observability(frame, area, model),
    }
}

fn stack_marked(state: &StackState, theme: Theme) -> Vec<Span<'static>> {
    let text = state.text();
    let word = match state {
        StackState::Up { running, total } if running != total => "degraded",
        _ => text.split(' ').next().unwrap_or_default(),
    };
    theme.marked(word, text.clone())
}

fn state_width(model: &Model, indices: impl Iterator<Item = usize>) -> usize {
    indices
        .map(|index| model.stack_state(index).text().chars().count() + MARK_WIDTH)
        .max()
        .unwrap_or(0)
}

fn marked_parts(theme: Theme, word: &str, text: String) -> Vec<(String, Style)> {
    theme
        .marked(word, text)
        .into_iter()
        .map(|span| (span.content.into_owned(), span.style))
        .collect()
}

pub(crate) fn marked_width<const N: usize, S: AsRef<str>>(rows: &[[S; N]], column: usize) -> usize {
    rows.iter()
        .map(|row| text_width(row[column].as_ref()) + MARK_WIDTH)
        .max()
        .unwrap_or(0)
}

fn services(frame: &mut Frame, area: Rect, model: &Model, links: &mut Vec<Link>) {
    if model.tab() == Tab::Terminal {
        detail(frame, area, model, area.width >= WIDE, links);
        return;
    }
    let [left, right] = service_panes(model, area);
    service_list(frame, left, model);
    detail(frame, right, model, area.width >= WIDE, links);
}

fn panes(area: Rect, left_width: u16) -> [Rect; 2] {
    Layout::horizontal([Constraint::Length(left_width), Constraint::Min(0)]).areas(area)
}

fn service_panes(model: &Model, area: Rect) -> [Rect; 2] {
    let left_width = if area.width >= HALVES {
        let row = GUTTER + MARK_WIDTH + OPENS_WIDTH + usize::from(BORDERS);
        let needed = service_widths(&service_cells(model))
            .iter()
            .fold(row, |sum, width| sum + width + 2)
            - 2;
        let needed = u16::try_from(needed).unwrap_or(u16::MAX);
        (area.width / 2 + 4).max(needed.min(area.width.saturating_sub(RIGHT_LEAST)))
    } else {
        LEFT_NARROW
    };
    panes(area, left_width)
}

pub(crate) fn sonda_overflow(model: &Model, area: Rect) -> usize {
    let (_, [_, _, _, body, _, _]) = regions(model, area);
    view::details_overflow(model.sonda(), service_content(model, body))
}

fn service_content(model: &Model, body: Rect) -> Rect {
    let [_, right] = service_panes(model, body);
    let [_, content] = tab_content(right);
    content
}

fn service_list(frame: &mut Frame, area: Rect, model: &Model) {
    let title = match up_count(model) {
        Some(count) => format!(" services {count} "),
        None => " services ".to_string(),
    };
    let block = boxed(model, Holder::Services).title_top(title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if model.services().is_empty() {
        if !model.tab_line_shown() {
            let sentence = "no services in this environment".to_string();
            dim_line(frame, inner, sentence, model.theme());
        }
        return;
    }
    service_rows(frame, inner, model);
}

fn stack_list(
    frame: &mut Frame,
    area: Rect,
    model: &Model,
    block: Block,
    indices: &[usize],
    selected: Option<usize>,
    target: fn(usize) -> Target,
) {
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let longest = indices
        .iter()
        .map(|index| text_width(&model.stacks()[*index].name))
        .max()
        .unwrap_or(0);
    let columns = [
        Column {
            grow: true,
            ..column("", longest)
        },
        Column {
            cramped: Cramped::Narrows,
            ..column("", state_width(model, indices.iter().copied()))
        },
    ];
    let at = indices.iter().position(|index| Some(*index) == selected);
    let rows = indices
        .iter()
        .map(|&index| TableRow {
            failed: model.failed(&target(index)),
            opens: true,
            ..table_row(vec![
                Line::from(model.stacks()[index].name.clone()),
                Line::from(stack_marked(model.stack_state(index), model.theme())),
            ])
        })
        .collect();
    let theme = model.theme();
    table(
        frame,
        inner,
        &columns,
        rows,
        at.unwrap_or(0),
        at.is_some(),
        theme,
    );
}

fn up_count(model: &Model) -> Option<String> {
    let services = model.services();
    let up = services
        .iter()
        .filter(|service| {
            service.state == RUNNING
                || (service.state == EXTERNAL && service.health.as_deref() == Some("ok"))
        })
        .count();
    (!services.is_empty()).then(|| format!("{up} of {} up", services.len()))
}

const SERVICE_TITLES: [&str; 6] = ["SERVICE", "STATE", "HEALTH", "PORT", "AGE", "ROLE"];

fn service_cells(model: &Model) -> Vec<[String; 6]> {
    model
        .services()
        .iter()
        .map(|service| {
            let [state, _] = state_texts(service);
            [
                service.name.clone(),
                state,
                service_health(service).1.to_string(),
                service.port.clone().unwrap_or("—".to_string()),
                service.age.as_deref().map_or("—".to_string(), short_age),
                role_word(&service.name).unwrap_or_default().to_string(),
            ]
        })
        .collect()
}

fn service_widths(cells: &[[String; 6]]) -> [usize; 6] {
    let mut widths = widest(SERVICE_TITLES, cells);
    widths[2] = widths[2].max(marked_width(cells, 2));
    widths
}

fn chip(text: &str, style: Style) -> Span<'static> {
    Span::styled(format!(" {text} "), style)
}

fn chip_width(text: &str) -> usize {
    text_width(text) + 2
}

fn say_without_health(
    columns: &mut Vec<Column>,
    rows: &mut [TableRow],
    words: &[(&str, String, Role)],
    width: usize,
    theme: Theme,
) {
    if kept_widths(columns, rows, width)[2].is_some() {
        return;
    }
    columns.truncate(2);
    columns[1].width = words
        .iter()
        .map(|(word, ..)| text_width(word))
        .fold(text_width(&columns[1].title), usize::max);
    for (row, (word, _, role)) in rows.iter_mut().zip(words) {
        let style = match row.style {
            Some(_) => Style::new(),
            None => theme.role(*role),
        };
        row.cells.truncate(1);
        row.cells.push(Line::styled(word.to_string(), style));
    }
    if kept_widths(columns, rows, width)[1].is_some() {
        return;
    }
    columns.truncate(1);
    for (row, (.., role)) in rows.iter_mut().zip(words) {
        if *role == Role::Good {
            row.cells.truncate(1);
        }
    }
    columns[0].width = rows
        .iter()
        .filter_map(|row| match row.cells.as_slice() {
            [name, word] => Some(name.width() + 1 + word.width()),
            _ => None,
        })
        .fold(columns[0].width, usize::max);
    let opens = opens_width(rows);
    let free = width.saturating_sub(column_gap(columns, opens, width) + opens);
    for (row, (_, short, _)) in rows.iter_mut().zip(words) {
        if let [name, long] = row.cells.as_slice() {
            let short = Line::styled(short.clone(), long.style);
            row.cells = vec![with_word(name.clone(), short, free)];
        }
    }
}

fn service_rows(frame: &mut Frame, area: Rect, model: &Model) {
    let theme = model.theme();
    let services = model.services();
    let healths: Vec<(&str, &str)> = services.iter().map(service_health).collect();
    let cells = service_cells(model);
    let widths = service_widths(&cells);
    let mut columns: Vec<Column> = SERVICE_TITLES
        .iter()
        .zip(widths)
        .zip([
            Cramped::Stays,
            Cramped::Leaves(4),
            Cramped::Leaves(3),
            Cramped::Leaves(2),
            Cramped::Leaves(1),
            Cramped::Leaves(0),
        ])
        .enumerate()
        .map(|(index, ((title, width), cramped))| match index {
            0 => Column {
                grow: true,
                least: title.len() + MARK_WIDTH,
                ..column(format!("  {title}"), width + MARK_WIDTH)
            },
            _ => Column {
                right: matches!(index, 3 | 4),
                cramped,
                ..column(*title, width)
            },
        })
        .collect();
    let words: Vec<(&str, String, Role)> = services
        .iter()
        .zip(&cells)
        .zip(&healths)
        .map(|((service, row), (health_word, _))| {
            let shown = state(&service.state).role;
            match attention([shown, state(health_word).role]) {
                Some(role) if role != shown => {
                    (row[2].as_str(), short_health(&row[2]).to_string(), role)
                }
                _ => {
                    let [_, short] = state_texts(service);
                    (row[1].as_str(), short, shown)
                }
            }
        })
        .collect();
    let at = model.selected_service();
    let mut rows: Vec<TableRow> = services
        .iter()
        .zip(&cells)
        .zip(&healths)
        .enumerate()
        .map(|(index, ((service, row), (health_word, _)))| {
            let shown = state(&service.state);
            let health = state(health_word);
            let mut cells = vec![Line::from(vec![
                Span::styled(theme.glyph(shown.mark), theme.role(shown.role)),
                Span::raw(" "),
                Span::raw(row[0].clone()),
            ])];
            for (column, text) in row.iter().cloned().enumerate().skip(1) {
                cells.push(match column {
                    1 => Line::styled(text, theme.role(shown.role)),
                    2 => Line::from(theme.marked(health_word, text)),
                    3 => Line::from(text),
                    _ => Line::styled(text, theme.dim()),
                });
            }
            let style = match attention([shown.role, health.role]) {
                _ if index == at && !model.title_row() => None,
                Some(role) => {
                    for line in &mut cells {
                        *line = line.spans.iter().map(|span| span.content.clone()).collect();
                    }
                    Some(theme.chip(role))
                }
                None => None,
            };
            TableRow {
                style,
                opens: model.stack_drawn().is_some(),
                ..table_row(cells)
            }
        })
        .collect();
    say_without_health(
        &mut columns,
        &mut rows,
        &words,
        usize::from(area.width),
        theme,
    );
    table(frame, area, &columns, rows, at, !model.title_row(), theme);
    if model.title_row() {
        let header = Rect { height: 1, ..area };
        frame.buffer_mut().set_style(header, theme.selected_row());
        let bar = Span::styled(theme.glyph(Mark::Bar), theme.accent());
        frame.render_widget(Paragraph::new(bar), Rect { width: 1, ..header });
    }
}

fn role_word(name: &str) -> Option<&'static str> {
    SERVICES
        .iter()
        .find(|row| row.compose == name)
        .map(|row| match row.service {
            Service::Sonda => "simulator",
            _ => row.word,
        })
}

fn short_age(age: &str) -> String {
    let count = age
        .split(' ')
        .find_map(|word| word.parse::<u32>().ok())
        .unwrap_or(u32::from(!age.starts_with("Less")));
    let unit = age.rsplit(' ').next().unwrap_or_default();
    let letter = if unit.starts_with("month") {
        "mo"
    } else {
        unit.get(..1).unwrap_or_default()
    };
    format!("{count}{letter}")
}

fn detail_box(frame: &mut Frame, area: Rect, model: &Model, wide: bool, title: String) -> Rect {
    let mark = model.set_mark(MarkedBox::View);
    marked_box(frame, area, boxed(model, Holder::Pane), title, &mark);
    let [tab_row, content] = tab_content(area);
    if model.tab_line_shown() {
        tabs(frame, tab_row, model, wide);
    }
    content
}

fn detail(frame: &mut Frame, area: Rect, model: &Model, wide: bool, links: &mut Vec<Link>) {
    let selected = model.services().get(model.selected_service());
    let title = selected.map_or_else(
        || " services ".to_string(),
        |service| format!(" {} ", service.name),
    );
    let content = detail_box(frame, area, model, wide, title);
    match model.tab() {
        Tab::Overview
        | Tab::Interfaces
        | Tab::Config
        | Tab::Timeline
        | Tab::Alerts
        | Tab::Metrics => service_overview(frame, content, model, links),
        Tab::Terminal => terminal_pane(frame, content, model),
        Tab::Logs => logs(frame, content, model),
        Tab::Sonda => {
            let part = |holder| match holder {
                Holder::Sonda(part) => Some(part),
                _ => None,
            };
            view::draw_in(
                frame,
                content,
                model.sonda(),
                model.now(),
                part(holder(model)),
                part(holder_behind(model)),
                model.theme(),
            );
            if let Some(sentence) = model.absent_sentence(Service::Sonda) {
                let top_row = Rect {
                    height: content.height.min(1),
                    ..content
                };
                clear(frame, top_row, model.theme());
                dim_line(frame, top_row, sentence, model.theme());
            }
            if model.focus() == Focus::List {
                let key_row = Rect {
                    y: content.bottom().saturating_sub(1),
                    height: 1,
                    ..content
                };
                clear(frame, key_row.intersection(content), model.theme());
            }
        }
    }
}

fn tabs(frame: &mut Frame, area: Rect, model: &Model, wide: bool) {
    let on_devices = model.workbench() == Workbench::Devices;
    let shown: &[Tab] = if on_devices {
        model.device_tabs()
    } else {
        model.service_tabs()
    };
    let word = model.drawn_session().map(|session| session.state.word());
    let width = usize::from(area.width)
        .saturating_sub(word.as_ref().map_or(0, |word| word.chars().count() + 2));
    let logs = if model.tab() != Tab::Logs {
        None
    } else if on_devices {
        model
            .device_logs()
            .map(|(device, _, following, _)| (device, following))
    } else {
        model
            .logs()
            .map(|(service, _, following, _)| (service, following))
    }
    .map(|(name, following)| (name, follow_word(following)));
    let status = |line: &Line| {
        let room = usize::from(area.width).saturating_sub(line.width() + 2);
        logs.and_then(|(name, mode)| {
            [format!("{name}  {mode}"), mode.to_string()]
                .into_iter()
                .find(|status| text_width(status) <= room)
        })
    };
    let line_in = |width: usize| {
        let plain = tab_line(shown, model.tab(), wide, width, model.theme(), |_| None);
        let counted = tab_line(
            shown,
            model.tab(),
            wide,
            width,
            model.theme(),
            |tab| match (on_devices, tab) {
                (true, Tab::Interfaces) => Some(model.interfaces().len()),
                (true, Tab::Timeline) => Some(model.timeline().len()),
                _ => None,
            },
        );
        if status(&counted) == status(&plain) {
            counted
        } else {
            plain
        }
    };
    let line = match logs {
        None => line_in(width),
        Some((name, mode)) => {
            let beside = |status: usize| width.saturating_sub(status + 2);
            let line_with = |status: usize| {
                [width, beside(status)]
                    .into_iter()
                    .map(line_in)
                    .find(|line| line.width() <= beside(status))
            };
            line_with(text_width(name) + 2 + mode.len())
                .or_else(|| line_with(mode.len()))
                .unwrap_or_else(|| line_in(beside(mode.len())))
        }
    };
    let status = status(&line);
    frame.render_widget(Paragraph::new(line), area);
    if let Some(word) = word {
        right(frame, area, Line::from(word), 0);
    }
    if let Some(status) = status {
        right(frame, area, Line::from(status), 0);
    }
}

fn follow_word(following: bool) -> &'static str {
    if following {
        "following"
    } else {
        "paused"
    }
}

fn tab_line(
    tabs: &[Tab],
    open: Tab,
    wide: bool,
    width: usize,
    theme: Theme,
    count: impl Fn(Tab) -> Option<usize>,
) -> Line<'static> {
    let (start, finish) = theme.open_tab_ends();
    let words = |counted: bool| -> Vec<(String, String)> {
        tabs.iter()
            .map(|tab| {
                let title = tab.title(wide);
                let mut letters = title.chars();
                let word = letters
                    .next()
                    .map(|first| first.to_uppercase().chain(letters).collect())
                    .unwrap_or_default();
                let badge = count(*tab)
                    .filter(|_| counted)
                    .map_or(String::new(), |count| format!(" {count}"));
                (word, badge)
            })
            .collect()
    };
    let shown = |words: &[(String, String)]| -> Vec<String> {
        tabs.iter()
            .zip(words)
            .map(|(tab, (word, badge))| {
                if *tab == open {
                    format!("{start}{word}{badge}{finish}")
                } else {
                    format!("{word}{badge}")
                }
            })
            .collect()
    };
    let line_width = |names: &[String]| {
        names
            .iter()
            .map(|name| name.chars().count() + 2)
            .sum::<usize>()
            .saturating_sub(2)
    };
    let counted = words(true);
    let words = if line_width(&shown(&counted)) <= width {
        counted
    } else {
        words(false)
    };
    let names = shown(&words);
    let titles: Vec<&str> = names.iter().map(String::as_str).collect();
    let at = tabs.iter().position(|tab| *tab == open).unwrap_or(0);
    let (first, end) = tab_window(&titles, at, width);
    let mut spans = Vec::new();
    if first > 0 {
        spans.push(Span::raw(format!("{} ", theme.glyph(Mark::Earlier))));
    }
    for (index, (tab, (word, badge))) in tabs.iter().zip(&words).enumerate().take(end).skip(first) {
        if index > first {
            spans.push(Span::raw("  "));
        }
        if *tab == open {
            let text = format!("{start}{word}{badge}{finish}");
            spans.push(Span::styled(text, theme.open_tab()));
        } else {
            spans.push(Span::styled(word.clone(), theme.dim()));
            if !badge.is_empty() {
                spans.push(Span::styled(badge.clone(), theme.count()));
            }
        }
    }
    if end < tabs.len() {
        spans.push(Span::raw(format!(" {}", theme.glyph(Mark::Step))));
    }
    Line::from(spans)
}

fn tab_window(titles: &[&str], open: usize, width: usize) -> (usize, usize) {
    let fits = |first: usize, end: usize| {
        let names: usize = titles[first..end]
            .iter()
            .map(|title| title.chars().count() + 2)
            .sum();
        let marks = 2 * (usize::from(first > 0) + usize::from(end < titles.len()));
        names - 2 + marks <= width
    };
    let mut first = 0;
    loop {
        let end = (first + 2..=titles.len())
            .rev()
            .find(|end| fits(first, *end))
            .unwrap_or(first + 1);
        if open < end || first >= open {
            return (first, end);
        }
        first += 1;
    }
}

type Link = (u16, u16, String, String);

fn service_overview(frame: &mut Frame, area: Rect, model: &Model, links: &mut Vec<Link>) {
    let (lines, found) = service_lines(model, usize::from(area.width), usize::from(area.height));
    let total = lines.len();
    frame.render_widget(Paragraph::new(lines), area);
    rows_mark(
        frame,
        border_below(area),
        0,
        usize::from(area.height),
        total,
    );
    for (column, row, text, url) in found {
        if row < area.height {
            let at = (area.x + column, area.y + row);
            underlined_link(frame, at, &text, url, model, links);
        }
    }
}

fn underlined_link(
    frame: &mut Frame,
    (x, y): (u16, u16),
    text: &str,
    url: String,
    model: &Model,
    links: &mut Vec<Link>,
) {
    let width = u16::try_from(text_width(text)).unwrap_or(u16::MAX);
    let underlined = Style::new().add_modifier(Modifier::UNDERLINED);
    frame
        .buffer_mut()
        .set_style(Rect::new(x, y, width, 1), underlined);
    if model.links() {
        links.push((x, y, text.to_string(), url));
    }
}

fn stands(buffer: &Buffer, x: u16, y: u16, text: &str) -> bool {
    let width = u16::try_from(text_width(text)).unwrap_or(u16::MAX);
    let mut whole = Buffer::empty(Rect::new(x, y, width, 1));
    whole.set_string(x, y, text, Style::new());
    (x..x + width).all(|x| buffer[(x, y)].symbol() == whole[(x, y)].symbol())
}

pub(crate) fn link(buffer: &mut Buffer, x: u16, y: u16, text: &str, url: &str) {
    let width = u16::try_from(text_width(text)).unwrap_or(u16::MAX);
    let Some(forced) = NonZeroU16::new(width) else {
        return;
    };
    let style = buffer[(x, y)].style();
    buffer[(x, y)]
        .set_symbol(&nobs_core::look::link(url, text))
        .set_style(style)
        .set_diff_option(CellDiffOption::ForcedWidth(forced));
    for covered in x + 1..x + width {
        buffer[(covered, y)].set_diff_option(CellDiffOption::Skip);
    }
}

fn state_texts(service: &crate::shell::Service) -> [String; 2] {
    match service.exit_code {
        Some(code) if service.state == "exited" => {
            [format!("exited ({code})"), format!("exit {code}")]
        }
        _ => [service.state.clone(), service.state.clone()],
    }
}

fn short_health(word: &str) -> &str {
    word.strip_prefix("http ").unwrap_or(word)
}

fn attention(roles: [Role; 2]) -> Option<Role> {
    [Role::Bad, Role::Warning]
        .into_iter()
        .find(|role| roles.contains(role))
}

fn service_health(service: &crate::shell::Service) -> (&str, &str) {
    match service.container_health.as_deref() {
        Some("healthy") => ("ok", "ok"),
        Some("unhealthy") => ("degraded", "degraded"),
        Some(health) => (health, health),
        None => {
            let probed = service.health.as_deref().unwrap_or("—");
            (probed, probed)
        }
    }
}

fn drop_blank_rows(parts: &mut [Vec<Line>], height: usize) {
    if parts.iter().map(Vec::len).sum::<usize>() > height {
        for part in parts {
            part.retain(|line| line.width() > 0);
        }
    }
}

fn with_newest_logs(
    facts: Vec<Line<'static>>,
    logs: Vec<Vec<Line<'static>>>,
    height: usize,
) -> Vec<Line<'static>> {
    let mut parts = vec![facts];
    parts.extend(logs);
    drop_blank_rows(&mut parts, height);
    parts.retain(|part| !part.is_empty());
    while parts.len() > 2 && parts.iter().map(Vec::len).sum::<usize>() > height {
        parts.remove(1);
    }
    parts.concat()
}

fn service_lines(model: &Model, width: usize, height: usize) -> (Vec<Line<'static>>, Vec<Link>) {
    let Some(service) = model.services().get(model.selected_service()) else {
        return (Vec::new(), Vec::new());
    };
    let side = side_width(width, SERVICE_SIDES_LEAST);
    let (width, right) = side.unwrap_or((width, width));
    let theme = model.theme();
    let heading = theme.heading();
    let known = SERVICES.iter().find(|row| row.compose == service.name);
    let tag = service
        .image
        .as_deref()
        .and_then(|image| image.rsplit_once(':'))
        .map(|(_, tag)| tag)
        .filter(|tag| !tag.contains('/'));
    let version = known
        .and_then(|row| model.version(row.service))
        .or(tag)
        .unwrap_or("—");
    let [state_text, _] = state_texts(service);
    let mut state_parts = vec![(
        format!(" {state_text} "),
        theme.chip(state(&service.state).role),
    )];
    if let Some(age) = service.age.as_deref() {
        state_parts.push((format!("  since {}", short_age(age)), theme.dim()));
    }
    let (health_word, health_text) = service_health(service);
    let probe = known
        .filter(|_| service.container_health.is_none() && service.health.is_some())
        .map(|row| row.health);
    let health_text = match probe {
        Some(_) => format!("last result {health_text}"),
        None => health_text.to_string(),
    };
    let mut health_parts = marked_parts(theme, health_word, health_text);
    if let Some(path) = probe {
        health_parts.push((format!(" · {path}"), theme.dim()));
    }
    let role = match (role_word(&service.name), known.map(|row| row.service)) {
        (Some(word), Some(Service::Sot)) => format!("{word} {}", model.sot()),
        (Some(word), _) => word.to_string(),
        (None, _) => "—".to_string(),
    };
    let plain = |text: String| vec![(text, Style::new())];
    let image = service.image.clone().unwrap_or("—".to_string());
    let grid = vec![
        vec![("image", plain(image)), ("role", plain(role))],
        vec![
            ("state", state_parts),
            ("version", plain(version.to_string())),
        ],
        vec![("health", health_parts)],
    ];
    let mut lines = grid_lines(&grid, width, theme, true);
    if let Some(role) = attention([state(&service.state).role, state(health_word).role]) {
        let wrapped = lines.len() > grid.len();
        let rows = [1, 2].map(|row| {
            if wrapped {
                grid[..row].iter().map(Vec::len).sum()
            } else {
                row
            }
        });
        for row in rows {
            let line = &mut lines[row];
            let spans = line
                .spans
                .iter()
                .map(|span| Span::raw(span.content.clone()));
            *line = row_style(
                Line::from(spans.collect::<Vec<_>>()),
                u16::try_from(width).unwrap_or(u16::MAX),
                theme.attention(role),
            );
        }
    }
    let given = known.and_then(|row| address_of(model, row.service));
    let mut ports: Vec<(String, Option<String>)> = Vec::new();
    for publisher in &service.publishers {
        let Some(published) = publisher.published_port.filter(|port| *port > 0) else {
            continue;
        };
        let protocol = publisher.protocol.as_deref().unwrap_or("tcp");
        let text = match publisher.target_port {
            Some(target) => format!("{published} → {target}/{protocol}"),
            None => format!("{published}/{protocol}"),
        };
        if ports.iter().all(|(seen, _)| *seen != text) {
            let local = (protocol == "tcp").then(|| format!("http://localhost:{published}"));
            ports.push((text, given.clone().or(local)));
        }
    }
    if ports.is_empty() && service.state == EXTERNAL {
        ports.extend(given.map(|url| ("address".to_string(), Some(url))));
    }
    let mut links = Vec::new();
    let ports_title = Line::styled("Ports", heading);
    if !ports.is_empty() {
        lines.extend([Line::raw(""), ports_title.clone()]);
        let widest = ports
            .iter()
            .map(|(text, _)| text_width(text))
            .max()
            .unwrap_or(0);
        for (index, (text, url)) in ports.into_iter().enumerate() {
            let column = widest + 3;
            let address = url.as_deref().map_or(String::new(), |url| {
                fit(url, width.saturating_sub(column))
                    .trim_end()
                    .to_string()
            });
            if let Some(url) = url.filter(|_| !address.is_empty()) {
                links.push((column, index + 1, address.clone(), url));
            }
            let parts = vec![
                (
                    format!("{text}{}   ", " ".repeat(widest - text_width(&text))),
                    Style::new(),
                ),
                (address, theme.accent()),
            ];
            lines.push(fitted(parts, width));
        }
    }
    if let Some(needs) = model.depends(&service.name) {
        lines.extend([Line::raw(""), Line::styled("Depends on", heading)]);
        let pieces: Vec<Vec<(String, Style)>> = needs
            .iter()
            .map(|name| {
                let word = model
                    .services()
                    .iter()
                    .find(|other| other.name == *name)
                    .map_or("—", |other| other.state.as_str());
                let marked = state(word);
                vec![
                    (
                        format!("{} ", theme.glyph(marked.mark)),
                        theme.role(marked.role),
                    ),
                    (name.clone(), Style::new()),
                ]
            })
            .collect();
        lines.push(if pieces.is_empty() {
            Line::styled("none", theme.dim())
        } else {
            whole_parts(pieces, "   ", width)
        });
    }
    let mut last = Vec::new();
    let mut logs = Vec::new();
    if let Some((_, log, _, _)) = model.logs().filter(|(name, ..)| *name == service.name) {
        if side.is_none() {
            last.push(Line::raw(""));
        }
        last.push(Line::styled("Last lines", heading));
        if log.is_empty() {
            last.push(Line::styled("no lines yet", theme.dim()));
        }
        let start = log.len().saturating_sub(LAST_LINES);
        logs.extend(log[start..].iter().map(|line| {
            wrapped(crate::shell::stamped(line).1, right)
                .into_iter()
                .map(Line::from)
                .collect()
        }));
    }
    let (lines, last) = match side {
        Some(_) => (
            with_newest_logs(lines, Vec::new(), height),
            with_newest_logs(last, logs, height),
        ),
        None => {
            lines.extend(last);
            (with_newest_logs(lines, logs, height), Vec::new())
        }
    };
    let ports_at = lines
        .iter()
        .position(|line| *line == ports_title)
        .unwrap_or(0);
    let at = |value: usize| u16::try_from(value).unwrap_or(u16::MAX);
    let links = links
        .into_iter()
        .map(|(column, row, text, url)| (at(column), at(ports_at + row), text, url))
        .collect();
    match side {
        Some(_) => (side_by_side(lines, last, width), links),
        None => (lines, links),
    }
}

const LAST_LINES: usize = 5;
const SIDES_LEAST: usize = 100;
const SERVICE_SIDES_LEAST: usize = 80;
const SIDES_GAP: usize = 4;

fn side_width(width: usize, least: usize) -> Option<(usize, usize)> {
    (width >= least).then(|| {
        let left = (width - SIDES_GAP) * 3 / 5;
        (left, width - SIDES_GAP - left)
    })
}

fn line_spans(line: Line<'static>) -> Vec<Span<'static>> {
    let style = line.style;
    line.spans
        .into_iter()
        .map(|span| {
            let patched = style.patch(span.style);
            span.style(patched)
        })
        .collect()
}

fn side_by_side(
    left: Vec<Line<'static>>,
    right: Vec<Line<'static>>,
    side: usize,
) -> Vec<Line<'static>> {
    let right: Vec<Line<'static>> = right
        .into_iter()
        .skip_while(|line| line.width() == 0)
        .collect();
    let rows = left.len().max(right.len());
    let mut left = left.into_iter();
    let mut right = right.into_iter();
    (0..rows)
        .map(|_| {
            let line = left.next().unwrap_or_default();
            let used = line.width();
            let mut spans = line_spans(line);
            spans.push(Span::raw(" ".repeat(side.saturating_sub(used) + SIDES_GAP)));
            spans.extend(right.next().map(line_spans).unwrap_or_default());
            Line::from(spans)
        })
        .collect()
}

type Fact<'a> = (&'a str, Vec<(String, Style)>);

fn grid_lines(grid: &[Vec<Fact>], width: usize, theme: Theme, fold: bool) -> Vec<Line<'static>> {
    let size = |parts: &[(String, Style)]| -> usize {
        parts.iter().map(|(text, _)| text_width(text)).sum()
    };
    let label = |column: usize| {
        grid.iter()
            .filter_map(|row| row.get(column))
            .map(|(name, _)| name.len())
            .max()
            .unwrap_or(0)
    };
    let value = |column: usize| {
        grid.iter()
            .filter_map(|row| row.get(column))
            .map(|(_, value)| size(value))
            .max()
            .unwrap_or(0)
    };
    let followed = |column: usize| {
        grid.iter()
            .filter(|row| column + 1 < row.len())
            .map(|row| size(&row[column].1))
            .max()
            .unwrap_or(0)
    };
    let columns = grid.iter().map(Vec::len).max().unwrap_or(0);
    let needed = (0..columns)
        .map(|column| label(column) + 2 + value(column))
        .sum::<usize>()
        + 3 * columns.saturating_sub(1);
    if fold && needed > width && columns > 1 {
        let single: Vec<Vec<Fact>> = grid
            .iter()
            .flatten()
            .map(|cell| vec![cell.clone()])
            .collect();
        return grid_lines(&single, width, theme, fold);
    }
    grid.iter()
        .map(|row| {
            let cells = row
                .iter()
                .enumerate()
                .map(|(column, (name, shown))| {
                    let named = label(column);
                    let padded = shown.first().is_some_and(|(text, _)| text.starts_with(' '));
                    let gap = 2 - usize::from(padded);
                    let mut parts =
                        vec![(format!("{name:<named$}{}", " ".repeat(gap)), theme.dim())];
                    parts.extend(shown.iter().cloned());
                    if column + 1 < row.len() {
                        let room = (named + 2 + followed(column)).saturating_sub(size(&parts));
                        parts.push((" ".repeat(room), Style::new()));
                    }
                    parts
                })
                .collect();
            whole_parts(cells, "   ", width)
        })
        .collect()
}

fn logs(frame: &mut Frame, area: Rect, model: &Model) {
    let Some((_, lines, following, scroll)) = model.logs() else {
        return;
    };
    let end = if following {
        lines.len()
    } else {
        lines.len().saturating_sub(scroll)
    };
    let start = end.saturating_sub(usize::from(area.height));
    let shown: Vec<Line> = lines[start..end]
        .iter()
        .map(|line| {
            let (stamp, text) = crate::shell::stamped(line);
            let time = stamp.split_once('T').map_or(stamp, |(_, time)| time);
            let clock = time.get(..8).unwrap_or(time);
            log_line(clock, None, text, usize::from(area.width), model.theme())
        })
        .collect();
    frame.render_widget(Paragraph::new(shown), area);
    rows_mark(frame, border_below(area), start, end - start, lines.len());
}

pub(crate) fn first_row(selected: usize, room: usize) -> usize {
    (selected + 1).saturating_sub(room)
}

pub(crate) fn table_room(area: Rect) -> usize {
    usize::from(area.height).saturating_sub(1)
}

pub(crate) fn border_below(inner: Rect) -> Rect {
    Rect::new(inner.x + 1, inner.bottom(), inner.width, 1)
}

pub(crate) fn rows_mark(frame: &mut Frame, free: Rect, first: usize, room: usize, total: usize) {
    let below = total.saturating_sub(first + room);
    let mark = match (first, below) {
        (0, 0) => return,
        (0, below) => format!("↓{below}"),
        (above, 0) => format!("↑{above}"),
        (above, below) => format!("↑{above} ↓{below}"),
    };
    let line = format!(" {mark} ");
    if line.chars().count() + 2 <= usize::from(free.width) {
        right(frame, free, Line::from(line), 2);
    }
}

fn fitted(parts: Vec<(String, Style)>, width: usize) -> Line<'static> {
    let total: usize = parts
        .iter()
        .map(|(text, _)| Span::raw(text.as_str()).width())
        .sum();
    let cut = total > width;
    let mut left = if cut { width.saturating_sub(1) } else { total };
    let mut spans = Vec::new();
    for (text, style) in parts {
        let mut kept = String::new();
        for sign in text.chars() {
            let size = Span::raw(sign.to_string()).width();
            if size > left {
                left = 0;
                break;
            }
            left -= size;
            kept.push(sign);
        }
        spans.push(Span::styled(kept, style));
    }
    if cut {
        spans.push(Span::raw("…"));
    }
    Line::from(spans)
}

fn device_panes(model: &Model, area: Rect) -> [Rect; 2] {
    let left_width = if area.width < WIDE {
        LEFT_NARROW
    } else if model.workbench() != Workbench::Devices {
        LEFT_DEVICES
    } else {
        let full = full_device_list(model);
        let sides = u16::try_from(SIDES_LEAST).unwrap_or(u16::MAX) + BORDERS + 1;
        if full + sides <= area.width {
            full.max(LEFT_DEVICES)
        } else {
            LEFT_DEVICES
        }
    };
    panes(area, left_width)
}

fn tab_content(area: Rect) -> [Rect; 2] {
    let inner = Block::bordered().inner(area);
    let blank = u16::from(inner.height >= TAB_GAP_LEAST);
    let [tab_row, _, content] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(blank),
        Constraint::Min(0),
    ])
    .areas(inner);
    let margin = content.width.min(1);
    let content = Rect {
        x: content.x + margin,
        width: content.width - margin,
        ..content
    };
    [tab_row, content]
}

fn device_content(model: &Model, body: Rect) -> Rect {
    let [_, right] = device_panes(model, body);
    let [_, content] = tab_content(right);
    content
}

fn devices(frame: &mut Frame, area: Rect, model: &Model) {
    let wide = area.width >= WIDE;
    if model.tab() == Tab::Terminal {
        device_detail(frame, area, model, wide);
        return;
    }
    let [left, right] = device_panes(model, area);
    device_list(frame, left, model, wide);
    device_detail(frame, right, model, wide);
}

fn device_list(frame: &mut Frame, area: Rect, model: &Model, wide: bool) {
    let visible = model.visible_devices();
    let focused = holder(model) == Holder::Devices;
    let block = framed(model.theme(), focused);
    let inner = block.inner(area);
    let title = format!(" devices {} ", visible.len());
    let mark = model.set_mark(MarkedBox::DeviceList);
    marked_box(frame, area, block, title, &mark);
    let [list, separator, alerts] = list_and_box(inner);
    let first = match model.device_note() {
        Some(note) => {
            dim_line(frame, list, note, model.theme());
            None
        }
        None => Some(device_rows(frame, list, model, &visible, wide)),
    };
    let count = alerts_cell(model, &model.alerts().len().to_string());
    let row = Rect::new(area.x, separator.y, area.width, 1);
    let room = table_room(list);
    let window = first.map(|first| (first, room, visible.len()));
    let border = edge(model.theme(), focused);
    separator_line(frame, row, &format!("alerts {count}"), window, border);
    alert_rows(frame, alerts, model, wide);
}

fn list_and_box(inner: Rect) -> [Rect; 3] {
    let box_height = (inner.height / 4).max(ALERTS_LEAST);
    Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(box_height),
    ])
    .areas(inner)
}

fn alerts_answer(model: &Model) -> bool {
    has_answer(model.reach(Service::Alerts), model.alerts_ok())
}

fn has_answer(reach: Reach, answered: bool) -> bool {
    reach == Reach::Answers && answered
}

fn alerts_cell(model: &Model, shown: &str) -> String {
    answer_cell(model.reach(Service::Alerts), model.alerts_ok(), shown)
}

fn answer_cell(reach: Reach, answered: bool, shown: &str) -> String {
    if has_answer(reach, answered) {
        shown.to_string()
    } else {
        cell(reach, "?").to_string()
    }
}

fn cell(reach: Reach, shown: &str) -> &str {
    match reach {
        Reach::Answers => shown,
        Reach::NoAnswer => "?",
        Reach::Unknown | Reach::NotInLab | Reach::StackDown => "—",
    }
}

fn dim_line(frame: &mut Frame, area: Rect, text: String, theme: Theme) {
    dim_lines(frame, area, vec![text], theme);
}

fn separator_line(
    frame: &mut Frame,
    row: Rect,
    title: &str,
    window: Option<(usize, usize, usize)>,
    border: Style,
) {
    let set = line::ROUNDED;
    let label = format!(" {title} ");
    let head = format!("{}{label}", set.vertical_right);
    let fill = usize::from(row.width).saturating_sub(text_width(&head) + 1);
    let line = Line::from(vec![
        Span::styled(set.vertical_right, border),
        Span::raw(label),
        Span::styled(
            format!("{}{}", set.horizontal.repeat(fill), set.vertical_left),
            border,
        ),
    ]);
    frame.render_widget(Paragraph::new(line), row);
    if let Some((first, room, total)) = window {
        let title = u16::try_from(text_width(&head) - 1).unwrap_or(u16::MAX);
        let free = Rect {
            x: row.x + title,
            width: row.width.saturating_sub(title),
            ..row
        };
        rows_mark(frame, free, first, room, total);
    }
}

fn alert_cells(model: &Model) -> Vec<(&'static str, String)> {
    let alerts = model.reach(Service::Alerts);
    model
        .device_rows()
        .iter()
        .map(|row| match (alerts, row.alerts) {
            (Reach::Answers, Some((0, _))) => ("", String::new()),
            (Reach::Answers, Some((count, true))) => ("critical", count.to_string()),
            (Reach::Answers, Some((count, false))) => ("warning", count.to_string()),
            (reach, _) => {
                let shown = cell(reach, "?");
                (shown, shown.to_string())
            }
        })
        .collect()
}

fn health_cell(model: &Model, health: devices::Health) -> &'static str {
    match model.reach(Service::Metrics) {
        Reach::NoAnswer => devices::Health::Unknown.text(),
        reach => cell(reach, health.text()),
    }
}

fn device_name(model: &Model, row: &devices::ListRow) -> Line<'static> {
    let theme = model.theme();
    let open = model
        .session_of(&row.name)
        .is_some_and(|session| session.state.marked());
    let mark = if open {
        Span::raw("t")
    } else if row.maintenance {
        let maintenance = state("maintenance");
        let sign = theme
            .emoji(Emoji::Maintenance)
            .unwrap_or(theme.glyph(maintenance.mark));
        Span::styled(sign, theme.role(maintenance.role))
    } else {
        Span::raw(" ")
    };
    let gap = " ".repeat(MARK_WIDTH.saturating_sub(mark.width()).max(1));
    Line::from(vec![mark, Span::raw(format!("{gap}{}", row.name))])
}

fn device_columns(model: &Model, wide: bool, full: bool) -> Vec<Column> {
    let rows = model.device_rows();
    let [health_title, alert_title] = if full {
        ["HEALTH", "ALERTS"]
    } else {
        ["HLTH", "ALRT"]
    };
    let alert_width = alert_cells(model)
        .iter()
        .map(|(_, count)| count.chars().count() + MARK_WIDTH)
        .max()
        .unwrap_or(0)
        .max(alert_title.len());
    let name_width = rows
        .iter()
        .map(|row| device_name(model, row).width())
        .fold("  NAME".len(), usize::max);
    let health_width = rows
        .iter()
        .map(|row| health_cell(model, row.health).chars().count())
        .fold(health_title.len(), usize::max)
        + MARK_WIDTH;
    let sync_width = rows
        .iter()
        .map(|row| sync_cell(model.agreement(&row.name)).1.chars().count())
        .fold(4, usize::max)
        + MARK_WIDTH;
    let mut columns = vec![Column {
        grow: true,
        ..column("  NAME", name_width)
    }];
    if wide {
        columns.push(Column {
            cramped: Cramped::Leaves(0),
            ..column("KIND", 4)
        });
    }
    columns.push(Column {
        cramped: Cramped::Narrows,
        ..column(health_title, health_width)
    });
    if wide {
        columns.push(Column {
            cramped: Cramped::Leaves(1),
            ..column("SYNC", sync_width)
        });
    }
    columns.push(Column {
        right: true,
        cramped: Cramped::Leaves(2),
        ..column(alert_title, alert_width)
    });
    columns
}

fn full_device_list(model: &Model) -> u16 {
    let width = roomy_width(&device_columns(model, true, true), OPENS_WIDTH);
    u16::try_from(width).unwrap_or(u16::MAX) + BORDERS
}

fn device_rows(
    frame: &mut Frame,
    area: Rect,
    model: &Model,
    visible: &[usize],
    wide: bool,
) -> usize {
    let rows = model.device_rows();
    let alert_cells = alert_cells(model);
    let full = wide && full_device_list(model) <= area.width + BORDERS;
    let columns = device_columns(model, wide, full);
    let cursor = model.cursor();
    let at = visible
        .iter()
        .position(|index| cursor == Cursor::Device(*index));
    let theme = model.theme();
    let mut lines = Vec::new();
    for ((row, index), (alert_word, count)) in rows.iter().zip(visible).zip(&alert_cells) {
        let mut cells = vec![device_name(model, row)];
        if wide {
            cells.push(Line::from(fit(&row.kind, 4)));
        }
        let health = health_cell(model, row.health);
        cells.push(Line::from(theme.marked(health, health)));
        if wide {
            let (word, text) = sync_cell(model.agreement(&row.name));
            cells.push(Line::from(theme.marked(word, text)));
        }
        cells.push(if count.is_empty() {
            Line::default()
        } else {
            Line::from(theme.marked(alert_word, count.clone()))
        });
        lines.push(TableRow {
            failed: model.failed(&Target::Device(row.name.clone())),
            opens: model.row_opens(Cursor::Device(*index)).is_some(),
            ..table_row(cells)
        });
    }
    table(
        frame,
        area,
        &columns,
        lines,
        at.unwrap_or(0),
        at.is_some(),
        theme,
    )
}

fn alert_rows(frame: &mut Frame, area: Rect, model: &Model, wide: bool) {
    let reach = model.reach(Service::Alerts);
    let theme = model.theme();
    if let Some(sentence) = absent(reach, row(Service::Alerts).word) {
        dim_line(frame, area, sentence, theme);
        return;
    }
    let shown = model.shown_alerts();
    let wall = model.wall_seconds();
    let names = model.names();
    let cells: Vec<[String; 5]> = shown
        .iter()
        .map(|alert| {
            let (name, device) = (alert_name(alert, &names), label(alert, &names.device));
            let first = if wide {
                label(alert, "alertname").to_string()
            } else {
                format!("{device}  {name}")
            };
            [
                first,
                name,
                device.to_string(),
                alert.state_word(),
                time::age(&alert.starts_at, wall),
            ]
        })
        .collect();
    let widths = widest(["", "", "", "", ""], &cells);
    let fits = |columns: &[Column]| {
        fixed_width(columns, 1) + 1 + OPENS_WIDTH + columns[0].width <= usize::from(area.width)
    };
    let mut columns = vec![Column {
        grow: true,
        ..column("", widths[0] + MARK_WIDTH)
    }];
    let try_add = |columns: &mut Vec<Column>, added: Column| {
        columns.push(added);
        let fit = wide && fits(columns);
        if !fit {
            columns.pop();
        }
        fit
    };
    let device_shown = try_add(&mut columns, column("", widths[2]));
    let state_shown = try_add(&mut columns, column("", widths[3]));
    columns[0].width = widths[1] + MARK_WIDTH;
    let which = wide && fits(&columns);
    if !which {
        columns[0].width = widths[0] + MARK_WIDTH;
    }
    let aged = try_add(
        &mut columns,
        Column {
            right: true,
            ..column("", widths[4])
        },
    );
    let rows = shown
        .iter()
        .zip(cells)
        .enumerate()
        .map(|(index, (alert, [first, name, device, state, age]))| {
            let mut marked = theme.marked(&state, state.clone());
            let word = marked.split_off(1);
            marked.push(Span::raw(if which { name } else { first }));
            let mut cells = vec![Line::from(marked)];
            if device_shown {
                cells.push(Line::styled(device, theme.dim()));
            }
            if state_shown {
                cells.push(Line::from(word));
            }
            if aged {
                cells.push(Line::styled(age, theme.dim()));
            }
            TableRow {
                style: Some(alert_style(alert, theme)),
                opens: model.row_opens(Cursor::Alert(index)).is_some(),
                ..table_row(cells)
            }
        })
        .collect();
    let at = match model.cursor() {
        Cursor::Alert(at) => Some(at),
        Cursor::Device(_) => None,
    };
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

fn label<'a>(alert: &'a Alert, name: &str) -> &'a str {
    alert.labels.get(name).map_or("—", String::as_str)
}

fn alert_name(alert: &Alert, names: &names::Names) -> String {
    let name = label(alert, "alertname");
    match [&names.interface, &names.bgp.peer]
        .into_iter()
        .find_map(|which| alert.labels.get(which))
    {
        Some(which) => format!("{name} {which}"),
        None => name.to_string(),
    }
}

fn alert_style(alert: &Alert, theme: Theme) -> Style {
    if alert.silenced || alert.inhibited {
        theme.dim()
    } else {
        Style::new()
    }
}

fn observability_parts(full: Rect, body: Rect) -> [Rect; 2] {
    let top = if full.width >= PANELS_WIDE && full.height >= PANELS_TALL {
        PANEL_HEIGHT
    } else {
        1
    };
    Layout::vertical([Constraint::Length(top), Constraint::Min(0)]).areas(body)
}

enum Shown {
    Absent(String, String),
    NoData,
    Count {
        number: f64,
        bad: bool,
        unit: String,
        extra: Option<String>,
        fold: (&'static str, String),
        key: Key,
    },
}

struct Panel {
    title: &'static str,
    shown: Shown,
}

fn reach_text(reach: Reach, service: Service) -> String {
    absent(reach, row(service).word).unwrap_or_else(|| match reach {
        Reach::Unknown => "no answer yet".to_string(),
        _ => "no answer".to_string(),
    })
}

fn panels(model: &Model) -> [Panel; 4] {
    let alerts = model.reach(Service::Alerts);
    let alerts_word = answer_cell(alerts, model.alerts_ok(), "");
    let metrics = model.reach(Service::Metrics);
    let metrics_word = answer_cell(metrics, model.metrics_ok(), "");
    let logs = model.reach(Service::Logs);
    let logs_word = cell(logs, "").to_string();
    let history = model.history();
    let window = model.window();
    let shown = |word: &str, service: Service, reach: Reach, count: Option<Shown>| {
        if !word.is_empty() {
            Shown::Absent(word.to_string(), reach_text(reach, service))
        } else {
            count.unwrap_or(Shown::NoData)
        }
    };
    let firing = Key::Environment(Series::Firing);
    let silenced = model.alerts().iter().filter(|alert| alert.silenced).count();
    let active = model
        .silences()
        .iter()
        .filter(|silence| silence.state == "active")
        .count();
    let series = Key::Environment(Series::TimeSeries);
    let lines = Key::Environment(Series::LogLines);
    let in_window = history.total(&lines, model.wall_seconds(), window);
    let window = devices::window_text(window);
    [
        Panel {
            title: "alerts",
            shown: shown(
                &alerts_word,
                Service::Alerts,
                alerts,
                Some(Shown::Count {
                    number: model
                        .alerts()
                        .iter()
                        .filter(|alert| {
                            matches!(
                                alert.state_word().as_str(),
                                "firing" | "silenced" | "inhibited"
                            )
                        })
                        .count() as f64,
                    bad: firing_count(model) > 0,
                    unit: "firing".to_string(),
                    extra: Some(format!("{silenced} silenced")),
                    fold: ("alerts ", " firing".to_string()),
                    key: firing,
                }),
            ),
        },
        Panel {
            title: "silences",
            shown: shown(
                &alerts_word,
                Service::Alerts,
                alerts,
                Some(Shown::Count {
                    number: active as f64,
                    bad: false,
                    unit: "active".to_string(),
                    extra: None,
                    fold: ("silences ", String::new()),
                    key: Key::Environment(Series::Silences),
                }),
            ),
        },
        Panel {
            title: "metrics",
            shown: shown(
                &metrics_word,
                Service::Metrics,
                metrics,
                history.last(&series).map(|number| Shown::Count {
                    number,
                    bad: false,
                    unit: "series".to_string(),
                    extra: Some(format!(
                        "{} of {} devices",
                        model.reporting(),
                        model.devices().len()
                    )),
                    fold: ("", " series".to_string()),
                    key: series.clone(),
                }),
            ),
        },
        Panel {
            title: "logs",
            shown: shown(
                &logs_word,
                Service::Logs,
                logs,
                in_window.map(|number| Shown::Count {
                    number,
                    bad: false,
                    unit: format!("lines in {window}"),
                    extra: None,
                    fold: ("logs ", format!(" in {window}")),
                    key: lines.clone(),
                }),
            ),
        },
    ]
}

fn bold(theme: Theme, bad: bool) -> Style {
    let style = if bad { theme.bad() } else { theme.title() };
    style.add_modifier(Modifier::BOLD)
}

fn panel_lines(model: &Model, shown: &Shown, width: u16) -> [Line<'static>; 2] {
    let theme = model.theme();
    match shown {
        Shown::Absent(word, text) => [
            fitted(marked_parts(theme, word, text.clone()), usize::from(width)),
            Line::raw(""),
        ],
        Shown::NoData => [Line::styled(NO_DATA, theme.dim()), Line::raw("")],
        Shown::Count {
            number,
            bad,
            unit,
            extra,
            key,
            ..
        } => {
            let number = format!("{number:.0}");
            let mut spans = vec![
                Span::styled(number.clone(), bold(theme, *bad)),
                Span::styled(format!(" {unit}"), theme.dim()),
            ];
            let used = number.chars().count() + 1 + unit.chars().count();
            if let Some(extra) = extra.as_ref().map(|extra| format!("  {extra}")) {
                if used + extra.chars().count() <= usize::from(width) {
                    spans.push(Span::styled(extra, theme.dim()));
                }
            }
            let values = model.history().buckets(
                key,
                model.wall_seconds(),
                model.window(),
                usize::from(width),
            );
            let style = if *bad {
                theme.warning()
            } else {
                theme.accent()
            };
            [Line::from(spans), spark(&values, width, style, theme)]
        }
    }
}

fn observability_panels(frame: &mut Frame, area: Rect, model: &Model) {
    let theme = model.theme();
    let panels = panels(model);
    if area.height < PANEL_HEIGHT {
        let gap = if theme.ascii() { " | " } else { " · " };
        let mut spans = Vec::new();
        for (index, panel) in panels.iter().enumerate() {
            spans.push(Span::styled(
                if index == 0 { " " } else { gap },
                theme.dim(),
            ));
            match &panel.shown {
                Shown::Count {
                    number, bad, fold, ..
                } => spans.extend([
                    Span::styled(fold.0, theme.dim()),
                    Span::styled(format!("{number:.0}"), bold(theme, *bad)),
                    Span::styled(fold.1.clone(), theme.dim()),
                ]),
                Shown::Absent(word, _) => {
                    spans.push(Span::styled(format!("{} {word}", panel.title), theme.dim()))
                }
                Shown::NoData => spans.push(Span::styled(
                    format!("{} {}", panel.title, dash(theme)),
                    theme.dim(),
                )),
            }
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
        return;
    }
    let boxes = Layout::horizontal([Constraint::Ratio(1, 4); 4]).split(area);
    for (panel, area) in panels.iter().zip(boxes.iter()) {
        let block = framed(theme, false)
            .title_top(Line::from(format!(" {} ", panel.title)))
            .padding(Padding::horizontal(1));
        let inner = block.inner(*area);
        frame.render_widget(block, *area);
        let lines = panel_lines(model, &panel.shown, inner.width);
        frame.render_widget(Paragraph::new(lines.to_vec()), inner);
    }
}

fn observability(frame: &mut Frame, area: Rect, model: &Model) {
    let [top, area] = observability_parts(frame.area(), area);
    observability_panels(frame, top, model);
    let visible = model.visible_alerts();
    let focused = holder(model) == Holder::Alerts;
    let mut views = tab_line(
        &OBSERVABILITY_TABS,
        model.tab(),
        area.width >= WIDE,
        usize::from(area.width),
        model.theme(),
        |_| None,
    )
    .spans;
    let count = format!(" {}", alerts_cell(model, &visible.len().to_string()));
    views.insert(1, Span::styled(count, model.theme().count()));
    let top: Vec<Span> = [Span::raw(" ")]
        .into_iter()
        .chain(views)
        .chain([Span::raw(" ")])
        .collect();
    let mut bottom = Vec::new();
    for (index, (label, word)) in health_words(model).into_iter().enumerate() {
        let gap = if index == 0 { " " } else { "  " };
        bottom.push(Span::raw(format!("{gap}{label} ")));
        bottom.extend(model.theme().marked(&word, word.clone()));
    }
    bottom.push(Span::raw(" "));
    let bottom = Line::from(bottom);
    let block = framed(model.theme(), focused).title_bottom(bottom);
    let inner = block.inner(area);
    marked_box(frame, area, block, top, &model.set_mark(MarkedBox::View));
    match model.tab() {
        Tab::Logs => logs_view(frame, inner, model),
        Tab::Metrics => metrics_view(frame, inner, model),
        _ => alerts_view(
            frame,
            area,
            inner,
            model,
            edge(model.theme(), focused),
            &visible,
        ),
    }
}

fn metrics_view(frame: &mut Frame, area: Rect, model: &Model) {
    let reach = model.reach(Service::Metrics);
    let theme = model.theme();
    if let Some(sentence) = absent(reach, row(Service::Metrics).word) {
        let lines = absent_lines(reach, sentence, Service::Metrics);
        dim_lines(frame, area, lines, theme);
        return;
    }
    if let Some(note) = model.device_note().filter(|_| !model.metrics_listed()) {
        dim_line(frame, area, note, theme);
        return;
    }
    let rows = model.metrics_rows();
    let [table_area, graph] = metrics_parts(model, area);
    let window = model.window();
    let titles: Vec<String> = ["INTERFACES UP".to_string()]
        .into_iter()
        .chain(
            model
                .found()
                .iter()
                .map(|kind| format!("{} UP", kind.title().to_uppercase())),
        )
        .collect();
    let name_width = rows
        .iter()
        .map(|row| text_width(&row.name))
        .fold("DEVICE".len(), usize::max);
    let last = devices::window_text(window);
    let traffic = format!("TRAFFIC IN, LAST {last}");
    let short_traffic = format!("TRAFFIC IN {last}");
    let used = GUTTER
        + MARK_WIDTH
        + name_width
        + titles
            .iter()
            .map(|title| title.chars().count() + 2)
            .sum::<usize>()
        + 2;
    let spark_width = usize::from(area.width)
        .saturating_sub(used + LAST_WIDTH + 1 + OPENS_WIDTH)
        .min(SPARK_WIDTH);
    let mut columns = vec![column("  DEVICE", name_width + MARK_WIDTH)];
    columns.extend(
        titles
            .iter()
            .map(|title| column(title.clone(), title.chars().count())),
    );
    let traffic_width = traffic.chars().count().max(spark_width + 1 + LAST_WIDTH);
    columns.push(Column {
        grow: true,
        ..column(traffic.clone(), traffic_width)
    });
    let history = model.history();
    let now = model.wall_seconds();
    let at = model.marked_metrics_row();
    let lines: Vec<TableRow> = rows
        .iter()
        .map(|row| {
            let health = state(row.health.text());
            let mut cells = vec![Line::from(vec![
                Span::styled(theme.glyph(health.mark), theme.role(health.role)),
                Span::raw(format!(" {}", row.name)),
            ])];
            if row.no_data {
                cells.push(Line::from("no data"));
            } else {
                let counts = [row.interfaces]
                    .into_iter()
                    .chain(model.found().iter().map(|kind| match kind {
                        names::Kind::Bgp => row.sessions,
                    }));
                for (count, title) in counts.zip(&titles) {
                    let width = title.chars().count();
                    cells.push(match count {
                        Some((up, of)) => Line::from(bar(up, of, width, theme)),
                        None => Line::styled("?", theme.dim()),
                    });
                }
                let key = Key::Device(row.name.clone(), Series::TrafficIn);
                let values = history.buckets(&key, now, window, spark_width);
                cells.push(
                    match history
                        .last(&key)
                        .filter(|_| values.iter().any(Option::is_some))
                    {
                        Some(last) => {
                            let spark_width = u16::try_from(spark_width).unwrap_or(u16::MAX);
                            let mut spans =
                                spark(&values, spark_width, theme.accent(), theme).spans;
                            spans.push(Span::raw(format!(" {:>LAST_WIDTH$}", short(last))));
                            Line::from(spans)
                        }
                        None => Line::styled(dash(theme), theme.dim()),
                    },
                );
            }
            TableRow {
                style: row.no_data.then(|| theme.dim()),
                opens: true,
                ..table_row(cells)
            }
        })
        .collect();
    let room = grow_room(&columns, opens_width(&lines), usize::from(area.width));
    if text_width(&traffic) > room && text_width(&short_traffic) <= room {
        if let Some(column) = columns.last_mut() {
            column.title = short_traffic;
        }
    }
    table(
        frame,
        table_area,
        &columns,
        lines,
        at.unwrap_or(0),
        at.is_some(),
        theme,
    );
    if let Some(row) = at.filter(|_| graph.height > 0).map(|at| &rows[at]) {
        metrics_graph(frame, graph, model, &row.name);
    }
}

fn metrics_parts(model: &Model, inner: Rect) -> [Rect; 2] {
    let rows = u16::try_from(model.visible_metric_devices().len() + 1).unwrap_or(u16::MAX);
    let graph = inner.height.saturating_sub(rows).min(GRAPH_MOST);
    let graph = if graph < GRAPH_LEAST { 0 } else { graph };
    let [table, graph] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(graph)]).areas(inner);
    [table, graph]
}

fn metrics_graph(frame: &mut Frame, area: Rect, model: &Model, name: &str) {
    let theme = model.theme();
    let [_, heading, plot] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    let history = model.history();
    let (now, window) = (model.wall_seconds(), model.window());
    let traffic = Key::Device(name.to_string(), Series::TrafficIn);
    let points = history.within(&traffic, now, window);
    let (key, what, points) = if points.is_empty() {
        let up = Key::Device(name.to_string(), Series::InterfacesUp);
        let points = history.within(&up, now, window);
        (up, "interfaces up", points)
    } else {
        (traffic, "traffic in, bit/s", points)
    };
    let gap = if theme.ascii() { "-" } else { "·" };
    let title = Line::from(vec![
        Span::styled(format!(" {name} {gap} {what}"), bold(theme, false)),
        Span::styled(format!("   last {window} minutes"), theme.dim()),
    ]);
    frame.render_widget(Paragraph::new(title), heading);
    let max = points.iter().map(|(_, value)| *value).reduce(f64::max);
    if let (Some(max), Some(last)) = (max, history.last(&key)) {
        let text = format!("max {}  now {}", short(max), short(last));
        right(frame, heading, Line::styled(text, theme.dim()), 1);
    }
    chart(
        frame,
        plot,
        &points,
        (window_start(now, window), now),
        theme,
    );
}

fn logs_view(frame: &mut Frame, area: Rect, model: &Model) {
    lab_log_rows(frame, area, model);
    let [header, _] = header_and_rows(area);
    let mode = follow_word(model.lab_logs().1);
    right(frame, header, Line::from(mode), 1);
}

fn lab_log_rows(frame: &mut Frame, area: Rect, model: &Model) {
    let reach = model.reach(Service::Logs);
    if let Some(sentence) = absent(reach, row(Service::Logs).word) {
        let lines = absent_lines(reach, sentence, Service::Logs);
        dim_lines(frame, area, lines, model.theme());
        return;
    }
    if !model.log_lines_shown() {
        return;
    }
    let (lines, _, marked, held) = model.lab_logs();
    let [header, rows_area] = header_and_rows(area);
    let title = match held {
        Some(_) => " all devices".to_string(),
        None => format!(" all devices   {}", counted(lines.len(), "line")),
    };
    let width = usize::from(area.width);
    frame.render_widget(Paragraph::new(fit(&title, width)), header);
    let pad = lines
        .iter()
        .map(|(_, device, _)| text_width(device))
        .max()
        .unwrap_or(0);
    let rows = lines
        .iter()
        .enumerate()
        .map(|(at, (nanoseconds, device, text))| {
            let gutter = if marked == Some(at) { "> " } else { "  " };
            let mut line = log_line(
                &devices::clock_of(*nanoseconds),
                Some((device, pad)),
                text,
                width.saturating_sub(3 + OPENS_WIDTH),
                model.theme(),
            );
            line.spans.insert(0, Span::raw(gutter));
            line
        });
    let start = first_row(marked.unwrap_or(0), usize::from(rows_area.height));
    pane_rows(frame, rows_area, rows, start, lines.len());
    let opens = lines
        .iter()
        .map(|(_, device, _)| model.device_index(device).is_some());
    open_marks(frame, rows_area, start, opens, model.theme());
}

fn alerts_view(
    frame: &mut Frame,
    area: Rect,
    inner: Rect,
    model: &Model,
    border: Style,
    visible: &[usize],
) {
    let reach = model.reach(Service::Alerts);
    let theme = model.theme();
    if let Some(sentence) = absent(reach, row(Service::Alerts).word) {
        let lines = absent_lines(reach, sentence, Service::Alerts);
        dim_lines(frame, inner, lines, theme);
        return;
    }
    if model.shown_alerts().is_empty() {
        if alerts_answer(model) {
            dim_line(frame, inner, "none".to_string(), theme);
        }
        return;
    }
    let Some(selected) = model.selected_alert() else {
        alert_table(frame, inner, model, visible);
        return;
    };
    let [table, separator, lower] = list_and_box(inner);
    let first = alert_table(frame, table, model, visible);
    let room = table_room(table);
    let title = cut_whole(
        &[
            label(selected, "alertname"),
            label(selected, &model.names().device),
        ],
        "  ",
        usize::from(area.width).saturating_sub(4),
        Keep::Start,
    );
    let row = Rect::new(area.x, separator.y, area.width, 1);
    separator_line(
        frame,
        row,
        &title,
        Some((first, room, visible.len())),
        border,
    );
    alert_box(frame, lower, selected, theme);
}

fn absent_lines(reach: Reach, sentence: String, service: Service) -> Vec<String> {
    let service = row(service);
    let mut lines = vec![sentence];
    if reach == Reach::NotInLab {
        lines.extend([
            String::new(),
            "to add them, write the address in the environment's .env:".to_string(),
            format!(
                "  {}={}",
                service.setting.unwrap_or_default(),
                service.default
            ),
        ]);
    }
    lines
}

fn dim_lines(frame: &mut Frame, area: Rect, texts: Vec<String>, theme: Theme) {
    let width = usize::from(area.width);
    let lines: Vec<Line> = texts
        .into_iter()
        .map(|text| fitted(vec![(text, theme.dim())], width))
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn alert_table(frame: &mut Frame, area: Rect, model: &Model, visible: &[usize]) -> usize {
    let alerts = model.shown_alerts();
    let wall = model.wall_seconds();
    let names = model.names();
    let theme = model.theme();
    let rows: Vec<[String; 5]> = visible
        .iter()
        .map(|&index| {
            let alert = &alerts[index];
            let (name, state) = (alert_name(alert, &names), alert.state_word());
            [
                match theme.emoji(Emoji::Firing).filter(|_| state == "firing") {
                    Some(sign) => format!("{sign} {name}"),
                    None => name,
                },
                label(alert, &names.device).to_string(),
                label(alert, "severity").to_string(),
                state,
                time::age(&alert.starts_at, wall),
            ]
        })
        .collect();
    let titles = ["NAME", "DEVICE", "SEVERITY", "STATE", "SINCE"];
    let mut widths = widest(titles, &rows);
    for column in [2, 3] {
        widths[column] = widths[column].max(
            rows.iter()
                .map(|row| chip_width(&row[column]))
                .max()
                .unwrap_or(0),
        );
    }
    widths[3] = widths[3].max(STATE_WIDTH);
    let columns: Vec<Column> = titles
        .iter()
        .zip(widths)
        .zip([
            Cramped::Stays,
            Cramped::Leaves(3),
            Cramped::Leaves(1),
            Cramped::Leaves(2),
            Cramped::Leaves(0),
        ])
        .enumerate()
        .map(|(index, ((title, width), cramped))| Column {
            grow: index == 0,
            right: index == 4,
            cramped,
            ..column(*title, width)
        })
        .collect();
    let at = model.selected_alert_row();
    let body_rows = visible
        .iter()
        .zip(rows)
        .map(|(&index, [name, device, severity, state, since])| {
            let role = crate::theme::state(&severity).role;
            TableRow {
                style: Some(alert_style(&alerts[index], theme)),
                opens: model.alert_device(&alerts[index]).is_some(),
                ..table_row(vec![
                    Line::from(name),
                    Line::from(device),
                    Line::from(chip(&severity, theme.chip(role))),
                    Line::from(chip(&state, theme.chip(crate::theme::state(&state).role))),
                    Line::styled(since, theme.dim()),
                ])
            }
        })
        .collect();
    table(
        frame,
        area,
        &columns,
        body_rows,
        at.unwrap_or(0),
        at.is_some(),
        theme,
    )
}

fn alert_box(frame: &mut Frame, area: Rect, alert: &Alert, theme: Theme) {
    let width = usize::from(area.width);
    let text = ["summary", "description"]
        .into_iter()
        .find_map(|name| alert.annotations.get(name).map(|text| (name, text.clone())));
    let pairs: Vec<(&str, String)> = text
        .into_iter()
        .chain([
            ("started", time::clock(&alert.starts_at)),
            ("severity", label(alert, "severity").to_string()),
        ])
        .collect();
    let pad = pairs.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    let lines: Vec<Line> = pairs
        .into_iter()
        .map(|(name, value)| {
            fitted(
                vec![
                    (format!("{name:<pad$}  "), theme.dim()),
                    (value, Style::new()),
                ],
                width,
            )
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn device_detail(frame: &mut Frame, area: Rect, model: &Model, wide: bool) {
    let title = model.selected_device().map_or_else(
        || " devices ".to_string(),
        |device| format!(" {} ", device.name),
    );
    let content = detail_box(frame, area, model, wide, title);
    if let Some(note) = model.device_note() {
        dim_line(frame, content, note, model.theme());
        return;
    }
    match model.tab() {
        Tab::Overview => device_overview(frame, content, model),
        Tab::Timeline => timeline(frame, content, model),
        Tab::Logs => device_logs(frame, content, model),
        Tab::Interfaces => device_interfaces(frame, content, model, wide),
        Tab::Config => config_pane(frame, content, model),
        Tab::Terminal => terminal_pane(frame, content, model),
        Tab::Sonda | Tab::Alerts | Tab::Metrics => {}
    }
}

fn terminal_pane(frame: &mut Frame, area: Rect, model: &Model) {
    let name = match model.workbench() {
        Workbench::Services => model
            .services()
            .get(model.selected_service())
            .map(|service| service.name.clone()),
        _ => model.selected_device().map(|device| device.name.clone()),
    };
    let Some(name) = name else {
        return;
    };
    let Some(session) = model.drawn_session() else {
        let hint = format!("{TERMINAL_HINT} {name}");
        let line = fitted(vec![(hint, model.theme().dim())], usize::from(area.width));
        frame.render_widget(Paragraph::new(line), area);
        return;
    };
    let screen = session.screen.screen();
    let hidden = TermCursor::default().visibility(false);
    frame.render_widget(PseudoTerminal::new(screen).cursor(hidden), area);
    let (row, col) = screen.cursor_position();
    let at = Position::new(area.x.saturating_add(col), area.y.saturating_add(row));
    if session.state.typed() && !screen.hide_cursor() && area.contains(at) {
        frame.set_cursor_position(at);
    }
}

fn device_interfaces(frame: &mut Frame, area: Rect, model: &Model, wide: bool) {
    let interfaces = model.interfaces();
    let columns: &[usize] = if wide {
        &[0, 1, 2, 3, 4, 5]
    } else {
        &[0, 2, 3, 5]
    };
    let titles = ["INTERFACE", "INTENT", "ADMIN", "OPER", "PEER", "BGP"];
    let metrics = model.reach(Service::Metrics);
    let cells: Vec<[&str; 6]> = interfaces
        .iter()
        .map(|row| {
            [
                row.name.as_str(),
                row.intent.as_str(),
                cell(metrics, &row.admin),
                cell(metrics, &row.oper),
                row.peer.as_str(),
                if row.peer.is_empty() {
                    ""
                } else {
                    cell(metrics, &row.bgp)
                },
            ]
        })
        .collect();
    let mut widths = widest(titles, &cells);
    for column in [2, 3, 5] {
        widths[column] = widths[column].max(marked_width(&cells, column));
    }
    let width = usize::from(area.width);
    let theme = model.theme();
    let cramped = [
        Cramped::Stays,
        Cramped::Leaves(0),
        Cramped::Leaves(3),
        Cramped::Narrows,
        Cramped::Leaves(1),
        Cramped::Leaves(2),
    ];
    let shown: Vec<Column> = columns
        .iter()
        .map(|&index| Column {
            grow: index == 0,
            cramped: cramped[index],
            ..column(titles[index], widths[index])
        })
        .collect();
    let rows = cells
        .iter()
        .zip(&interfaces)
        .map(|(row, source)| {
            let cells = columns
                .iter()
                .map(|&column| {
                    let text = row[column].to_string();
                    if matches!(column, 2 | 3 | 5) && !text.is_empty() {
                        Line::from(theme.marked(row[column], text))
                    } else if source.differs {
                        Line::styled(text, theme.warning())
                    } else {
                        Line::from(text)
                    }
                })
                .collect();
            table_row(cells)
        })
        .collect();
    let [table_area, footer] = table_and_footer(area);
    let on_tabs = model.focus() == Focus::Tabs;
    let selected = model.interface_row();
    table(frame, table_area, &shown, rows, selected, on_tabs, theme);
    let differs = interfaces.iter().filter(|row| row.differs).count();
    let count = counted(interfaces.len(), "interface");
    let differs = format!("{differs} differs");
    frame.render_widget(
        Paragraph::new(cut_whole(&[&count, &differs], "  ", width, Keep::Start)),
        footer,
    );
}

fn table_and_footer(area: Rect) -> [Rect; 2] {
    Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area)
}

pub(crate) fn overview_overflow(model: &Model, area: Rect) -> usize {
    let (_, [_, _, _, body, _, _]) = regions(model, area);
    let content = device_content(model, body);
    overview_lines(
        model,
        usize::from(content.width),
        usize::from(content.height),
    )
    .len()
    .saturating_sub(usize::from(content.height))
}

fn device_overview(frame: &mut Frame, area: Rect, model: &Model) {
    let lines = overview_lines(model, usize::from(area.width), usize::from(area.height));
    let (room, total) = (usize::from(area.height), lines.len());
    let first = model.overview_scroll().min(total.saturating_sub(room));
    let shown: Vec<Line> = lines.into_iter().skip(first).collect();
    frame.render_widget(Paragraph::new(shown), area);
    rows_mark(frame, border_below(area), first, room, total);
}

fn overview_lines(model: &Model, width: usize, height: usize) -> Vec<Line<'static>> {
    let Some(device) = model.selected_device() else {
        return Vec::new();
    };
    let plain = Style::new();
    let theme = model.theme();
    let heading = theme.heading();
    let seen = model.devices_at().map_or("—".to_string(), |at| {
        format!("{}s ago", seconds(model, at))
    });
    let maintenance = if device.maintenance {
        marked_parts(theme, "maintenance", "maintenance".to_string())
    } else {
        vec![("no".to_string(), plain)]
    };
    let fact = |text: String| vec![(text, plain)];
    let mut grid = vec![
        vec![
            (
                "kind",
                fact(devices::kind_short(device.kind.as_deref()).to_string()),
            ),
            ("site", fact(device.site.clone().unwrap_or("—".to_string()))),
            ("role", fact(device.role.clone().unwrap_or("—".to_string()))),
        ],
        vec![
            ("maintenance", maintenance),
            ("sot", fact(model.sot())),
            ("seen", fact(seen)),
        ],
    ];
    if let Some(environment) = model.environment() {
        let reach = match environment.devices.reach {
            nobs_core::environment::Reach::Simulated => "simulated",
            nobs_core::environment::Reach::Ssh => "ssh",
        };
        grid.push(vec![("reach", fact(reach.to_string()))]);
    }
    let names = model.names();
    let latest = model.alerts().iter().find(|alert| {
        devices::alert_device(&names, alert) == Some(device.name.as_str())
            && alert.state_word() == "firing"
    });
    let alerts = model.reach(Service::Alerts);
    let alert_line = match latest {
        _ if !alerts_answer(model) => Line::styled(cell(alerts, "?").to_string(), theme.dim()),
        Some(alert) => {
            let severity = alert.labels.get("severity");
            let role = state(severity.map_or("", String::as_str)).role;
            let name = alert_name(alert, &names);
            let age = time::age(&alert.starts_at, model.wall_seconds());
            let mut pieces = vec![vec![
                (
                    format!("{} ", theme.glyph(state("firing").mark)),
                    theme.role(role),
                ),
                (name, plain),
            ]];
            pieces
                .extend(severity.map(|severity| vec![(format!(" {severity} "), theme.chip(role))]));
            pieces.push(vec![(format!("firing for {age}"), theme.dim())]);
            whole_parts(pieces, "   ", width)
        }
        None => Line::styled("none", theme.dim()),
    };
    let rows = graph_rows(model, &device.name);
    let side = side_width(width, SIDES_LEAST)
        .map(|(_, right)| {
            let least = grid_lines(&grid, width, theme, false)
                .iter()
                .map(Line::width)
                .max()
                .unwrap_or(0);
            let wanted = graph_text(&rows) + SPARK_WANTED;
            right.max(wanted.min(width.saturating_sub(SIDES_GAP + least)))
        })
        .filter(|right| *right >= graph_text(&rows) + SPARK_SIDE_LEAST);
    let metrics = model.reach(Service::Metrics);
    let window = model.window();
    let last = format!("last {}", devices::window_text(window));
    let graphs = |right: usize| {
        let room = right.saturating_sub(GRAPHS.len() + last.chars().count());
        let mut graphs = vec![Line::raw("")];
        graphs.push(if room > 0 {
            Line::from(vec![
                Span::styled(GRAPHS, heading),
                Span::raw(" ".repeat(room)),
                Span::styled(last.clone(), theme.dim()),
            ])
        } else {
            Line::styled(GRAPHS, heading)
        });
        match absent(metrics, row(Service::Metrics).word) {
            Some(sentence) => graphs.push(fitted(vec![(sentence, theme.dim())], right)),
            None => graphs.extend(graph_lines(model, &device.name, &rows, right)),
        }
        graphs
    };
    let mut states: Vec<(Session, String)> = model
        .session_states()
        .into_iter()
        .map(|(session, state)| {
            let shown = cell(metrics, &state).to_string();
            (session, shown)
        })
        .collect();
    states.sort_by_key(|(_, state)| state == "up");
    let bgp = names::Kind::Bgp;
    let mut sessions = Vec::new();
    if model.found().contains(&bgp) && !states.is_empty() {
        sessions.push(Line::raw(""));
        sessions.extend(session_lines(&states, bgp.title(), width, theme));
    }
    let alert_lines = vec![Line::raw(""), Line::styled("Alerts", heading), alert_line];
    let not_good = !sessions.is_empty()
        && metrics == Reach::Answers
        && states
            .iter()
            .any(|(_, state)| state != "up" && devices::session_read(state));
    let alerts_first = not_good || (latest.is_some() && alerts_answer(model));
    let (mut lines, below) = match side {
        Some(right) => {
            let left = width - SIDES_GAP - right;
            let facts = grid_lines(&grid, left, theme, false);
            (side_by_side(facts, graphs(right), left), Vec::new())
        }
        None => (grid_lines(&grid, width, theme, false), graphs(width)),
    };
    if alerts_first {
        lines.extend(alert_lines);
        lines.extend(sessions);
        lines.extend(below);
    } else {
        lines.extend(below);
        lines.extend(sessions);
        lines.extend(alert_lines);
    }
    drop_blank_rows(std::slice::from_mut(&mut lines), height);
    lines
}

const GRAPHS: &str = "Graphs";

const SPARK_WANTED: usize = 24;
const SPARK_SIDE_LEAST: usize = 20;

fn graph_rows(model: &Model, name: &str) -> Vec<(String, String, Series)> {
    let theme = model.theme();
    let history = model.history();
    let (now, window) = (model.wall_seconds(), model.window());
    let row = model.selected_metrics_row();
    let count = |pair: Option<(usize, usize)>| match pair {
        Some((_, 0)) => dash(theme).to_string(),
        Some((up, of)) => format!("{up} of {of}"),
        None => "?".to_string(),
    };
    let key = |series| Key::Device(name.to_string(), series);
    let mut graphs = vec![(
        "interfaces up".to_string(),
        count(row.as_ref().and_then(|row| row.interfaces)),
        Series::InterfacesUp,
    )];
    for (series, label) in [
        (Series::TrafficIn, "traffic in"),
        (Series::TrafficOut, "traffic out"),
    ] {
        let drawn = history
            .buckets(&key(series), now, window, 1)
            .iter()
            .any(Option::is_some);
        if let Some(last) = history.last(&key(series)).filter(|_| drawn) {
            graphs.push((label.to_string(), short(last), series));
        }
    }
    graphs.extend(model.found().iter().map(|kind| {
        let pair = row.as_ref().and_then(|row| match kind {
            names::Kind::Bgp if row.no_data => Some((0, 0)),
            names::Kind::Bgp => row.sessions,
        });
        (
            format!("{} up", kind.title()),
            count(pair),
            Series::Good(*kind),
        )
    }));
    graphs
}

fn graph_columns(graphs: &[(String, String, Series)]) -> (usize, usize) {
    let label = graphs
        .iter()
        .map(|(label, ..)| label.len())
        .max()
        .unwrap_or(0);
    let value = graphs
        .iter()
        .map(|(_, value, _)| value.chars().count())
        .max()
        .unwrap_or(0);
    (label, value)
}

fn graph_text(graphs: &[(String, String, Series)]) -> usize {
    let (label, value) = graph_columns(graphs);
    label + value + 6
}

fn graph_lines(
    model: &Model,
    name: &str,
    graphs: &[(String, String, Series)],
    width: usize,
) -> Vec<Line<'static>> {
    let theme = model.theme();
    let history = model.history();
    let (now, window) = (model.wall_seconds(), model.window());
    let key = |series| Key::Device(name.to_string(), series);
    let (label, value) = graph_columns(graphs);
    let cells = width.saturating_sub(graph_text(graphs)).max(SPARK_LEAST);
    graphs
        .iter()
        .map(|(text, shown, series)| {
            let series = *series;
            let values = history.buckets(&key(series), now, window, cells);
            let drawn = spark(
                &values,
                u16::try_from(cells).unwrap_or(u16::MAX),
                theme.accent(),
                theme,
            );
            let mut parts = vec![
                (format!("{text:<label$}   "), theme.dim()),
                (format!("{shown:<value$}   "), bold(theme, false)),
            ];
            parts.extend(
                line_spans(drawn)
                    .into_iter()
                    .map(|span| (span.content.into_owned(), span.style)),
            );
            fitted(parts, width)
        })
        .collect()
}

const SPARK_LEAST: usize = 8;

fn session_lines(
    states: &[(Session, String)],
    title: &str,
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    let (established, down, unread) = devices::session_counts(states);
    let mark = states
        .iter()
        .map(|(_, shown)| shown)
        .find(|shown| !devices::session_read(shown));
    let mut pieces = vec![
        vec![(title.to_string(), theme.heading())],
        vec![(format!("{} intended", states.len()), theme.dim())],
    ];
    let down_style = if down > 0 { theme.bad() } else { theme.dim() };
    let mut read = vec![
        (established, "established", theme.good()),
        (down, "down", down_style),
    ];
    if let Some(mark) = mark {
        pieces.push(vec![(format!("{unread} {mark}"), theme.dim())]);
        read.retain(|(count, ..)| *count > 0);
        read.reverse();
    }
    pieces.extend(
        read.into_iter()
            .map(|(count, word, style)| vec![(format!("{count} {word}"), style)]),
    );
    let mut lines = vec![whole_parts(pieces, "   ", width)];
    let peer = states
        .iter()
        .map(|(session, _)| text_width(&session.peer))
        .max()
        .unwrap_or(0);
    let family_of = |session: &Session| session.afi_safi.clone().unwrap_or("—".to_string());
    let family = states
        .iter()
        .map(|(session, _)| text_width(&family_of(session)))
        .max()
        .unwrap_or(0);
    let unmet: Vec<Option<String>> = states
        .iter()
        .map(|(session, shown)| {
            let expected = session.expected_state.as_deref()?;
            let wanted = if expected == "established" {
                "up"
            } else {
                expected
            };
            (wanted != shown && devices::session_read(shown)).then(|| expected.to_string())
        })
        .collect();
    let note = |expected: &String| format!("  expected {expected}");
    let longest = states
        .iter()
        .zip(&unmet)
        .map(|((_, shown), unmet)| {
            text_width(shown)
                + unmet
                    .as_ref()
                    .map_or(0, |expected| text_width(&note(expected)))
        })
        .max()
        .unwrap_or(0);
    let wide = 2 + peer + 2 + family + 2 + longest <= width;
    for ((session, shown), unmet) in states.iter().zip(unmet) {
        let role = state(shown).role;
        let mut parts = vec![
            (
                format!("{} ", theme.glyph(state(shown).mark)),
                theme.role(role),
            ),
            (format!("{}  ", fit(&session.peer, peer)), Style::new()),
        ];
        if wide {
            let shown = fit(&family_of(session), family);
            parts.push((format!("{shown}  "), theme.dim()));
        }
        parts.push((shown.clone(), theme.role(role)));
        let line = match unmet {
            Some(expected) => {
                parts.push((note(&expected), theme.dim()));
                let line = fitted(parts, width);
                let padding = width.saturating_sub(line.width());
                let mut spans = line.spans;
                spans.push(Span::raw(" ".repeat(padding)));
                Line::from(spans).style(theme.attention(Role::Bad))
            }
            None => fitted(parts, width),
        };
        lines.push(line);
    }
    lines
}

fn whole_parts(pieces: Vec<Vec<(String, Style)>>, gap: &str, width: usize) -> Line<'static> {
    let size = |piece: &[(String, Style)]| -> usize {
        piece.iter().map(|(text, _)| text_width(text)).sum()
    };
    let gap_size = gap.chars().count();
    let count = pieces.len();
    let mut kept = count;
    let mut used =
        pieces.iter().map(|piece| size(piece)).sum::<usize>() + gap_size * count.saturating_sub(1);
    if used > width {
        while kept > 1 && used + 2 > width {
            kept -= 1;
            used -= size(&pieces[kept]) + gap_size;
        }
    }
    let mut parts = Vec::new();
    for (index, piece) in pieces.into_iter().take(kept).enumerate() {
        if index > 0 {
            parts.push((gap.to_string(), Style::new()));
        }
        parts.extend(piece);
    }
    if kept < count {
        if let Some((text, _)) = parts.last_mut() {
            *text = text.trim_end().to_string();
        }
        parts.push((" …".to_string(), Style::new()));
    }
    fitted(parts, width)
}

fn kind_style(kind: devices::Kind, theme: Theme) -> Style {
    match kind {
        devices::Kind::Alert => theme.chip(Role::Bad),
        devices::Kind::Flow | devices::Kind::Rca => theme.filled(),
        devices::Kind::Log => theme.chip(Role::Dim),
    }
}

fn timeline_layout(model: &Model, area: Rect) -> (Vec<String>, [Rect; 3]) {
    let mut notes: Vec<String> = Vec::new();
    for sentence in [Service::Alerts, Service::Logs, Service::Flows]
        .into_iter()
        .filter_map(|service| model.absent_sentence(service))
    {
        if !notes.contains(&sentence) {
            notes.push(sentence);
        }
    }
    let parts = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(u16::try_from(notes.len()).unwrap_or(u16::MAX)),
    ])
    .areas(area);
    (notes, parts)
}

fn timeline(frame: &mut Frame, area: Rect, model: &Model) {
    let entries = model.timeline();
    let theme = model.theme();
    let (notes, [counts, rows, absent_rows]) = timeline_layout(model, area);
    let width = usize::from(absent_rows.width);
    let notes: Vec<Line> = notes
        .into_iter()
        .map(|sentence| fitted(vec![(sentence, theme.dim())], width))
        .collect();
    frame.render_widget(Paragraph::new(notes), absent_rows);
    let [alerts, flows, rcas, logs] = devices::counts(&entries);
    let last = format!("last {}", devices::window_text(model.window()));
    let alerts = format!("   alerts {alerts}");
    let flows = format!("  flows {flows}");
    let rcas = format!("  rca {rcas}");
    let logs = format!("  logs {logs}");
    let summary = cut_whole(
        &[&last, &alerts, &flows, &rcas, &logs],
        "",
        usize::from(area.width),
        Keep::Start,
    );
    frame.render_widget(Paragraph::new(summary), counts);
    let on_tabs = model.focus() == Focus::Tabs;
    let selected = model.timeline_row();
    let clocks: Vec<String> = entries
        .iter()
        .map(|entry| devices::clock_of(entry.nanoseconds))
        .collect();
    let time = "TIME";
    let columns = [
        column(
            time,
            clocks
                .iter()
                .map(|clock| clock.chars().count())
                .chain([time.len()])
                .max()
                .unwrap_or(0),
        ),
        column("KIND", chip_width("alert")),
        Column {
            grow: true,
            ..column("TEXT", 0)
        },
    ];
    let lines = entries
        .iter()
        .zip(clocks)
        .map(|(entry, clock)| TableRow {
            opens: model.timeline_opens(),
            ..table_row(vec![
                Line::styled(clock, theme.dim()),
                Line::from(chip(entry.kind.name(), kind_style(entry.kind, theme))),
                Line::from(entry.text.lines().next().unwrap_or("").to_string()),
            ])
        })
        .collect();
    table(frame, rows, &columns, lines, selected, on_tabs, theme);
    if let Some(entry) = model.popup_entry() {
        timeline_popup(frame, area, entry, model.popup_scroll(), model);
    }
}

fn popup_area(area: Rect) -> Rect {
    Rect::new(
        area.x + 2,
        area.y + 1,
        area.width.saturating_sub(4),
        area.height.saturating_sub(2),
    )
}

fn popup_lines(entry: &devices::Entry, width: u16) -> Vec<String> {
    entry
        .text
        .lines()
        .flat_map(|line| wrapped(line, usize::from(width)))
        .collect()
}

pub(crate) fn popup_overflow(model: &Model, area: Rect) -> usize {
    let Some(entry) = model.popup_entry() else {
        return 0;
    };
    let (_, [_, _, _, body, _, _]) = regions(model, area);
    let inner = Block::bordered().inner(popup_area(device_content(model, body)));
    popup_lines(entry, inner.width)
        .len()
        .saturating_sub(usize::from(inner.height))
}

fn timeline_popup(
    frame: &mut Frame,
    area: Rect,
    entry: &devices::Entry,
    scroll: usize,
    model: &Model,
) {
    let popup = popup_area(area);
    clear(frame, area, model.theme());
    let block = boxed(model, Holder::Entry)
        .title_top(format!(
            " {}  {} ",
            entry.kind.name(),
            devices::clock_of(entry.nanoseconds)
        ))
        .title_top(title_hint(keymap::CLOSES, model.theme()));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let lines = popup_lines(entry, inner.width);
    let (room, total) = (usize::from(inner.height), lines.len());
    let first = scroll.min(total.saturating_sub(room));
    let shown: Vec<Line> = lines.into_iter().skip(first).map(Line::from).collect();
    frame.render_widget(Paragraph::new(shown), inner);
    rows_mark(frame, border_below(inner), first, room, total);
}

fn menu_area(area: Rect) -> Rect {
    Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
    )
}

fn selected_line(buffer: &Buffer, area: Rect, mark: Style) -> Option<u16> {
    area.rows().rev().map(|row| row.y).find(|&y| {
        area.columns().any(|column| {
            let cell = &buffer[(column.x, y)];
            cell.modifier.contains(mark.add_modifier) && mark.bg.is_none_or(|bg| cell.bg == bg)
        })
    })
}

fn action_menu(frame: &mut Frame, area: Rect, model: &Model, row: usize) {
    let theme = model.theme();
    let rows = model.menu_rows();
    let hint_width = rows
        .iter()
        .map(|(action, _)| text_width(&model.menu_words(action)))
        .max()
        .unwrap_or(0);
    let mut lines = Vec::new();
    let mut typed_lines = Vec::new();
    let mut chosen = 0;
    for (index, (action, reason)) in rows.iter().enumerate() {
        let word = crate::actions::menu_word(action, reason.is_some(), model);
        let (kind, role) = if action.writes() {
            ("write", Role::Warning)
        } else {
            ("read", Role::Good)
        };
        let words = fit(&model.menu_words(action), hint_width);
        let spans = vec![
            Span::raw(" "),
            Span::styled(action.key.to_string(), theme.key()),
            Span::raw(format!("  {words} ")),
            chip(kind, theme.chip(role)),
            Span::raw(format!("· {word} ")),
        ];
        let style = match (index == row, reason.is_some()) {
            (true, _) => {
                chosen = lines.len();
                theme.selected_row()
            }
            (false, true) => theme.dim(),
            (false, false) => theme.base(),
        };
        lines.push(Line::from(spans).style(style));
        if let Some(reason) = reason {
            lines.push(Line::styled(format!("    {reason} "), theme.dim()));
            if let Some(typed) = model.menu_typed(action) {
                typed_lines.push((lines.len(), typed));
            }
        }
    }
    if rows.is_empty() {
        lines.push(Line::styled(" no actions here ", theme.dim()));
    }
    let title = " actions ";
    let content = lines
        .iter()
        .map(Line::width)
        .chain([title.len()])
        .max()
        .unwrap_or(0);
    let bounds = menu_area(area);
    let room = usize::from(bounds.width.saturating_sub(2)).min(content);
    chosen += typed_lines
        .iter()
        .filter(|(index, _)| *index <= chosen)
        .count();
    for (index, typed) in typed_lines.into_iter().rev() {
        let typed = cut_words(&typed, room.saturating_sub(5), Keep::Start);
        lines.insert(index, Line::styled(format!("    {typed} "), theme.dim()));
    }
    let width = u16::try_from(content + 2)
        .unwrap_or(u16::MAX)
        .min(bounds.width);
    let height = u16::try_from(lines.len() + 3)
        .unwrap_or(u16::MAX)
        .min(bounds.height);
    let selected = selected_line(frame.buffer_mut(), area, theme.selected_row());

    let top = selected.is_some_and(|y| y >= area.y + area.height / 2);
    let (y, height) = match selected {
        Some(y) if top => (bounds.y, height.min(y.saturating_sub(bounds.y))),
        Some(y) => {
            let y = (bounds.bottom() - height).max(y + 1);
            (y, bounds.bottom().saturating_sub(y))
        }
        None => (bounds.bottom() - height, height),
    };
    let popup = Rect::new(bounds.right() - width, y, width, height);
    clear(frame, popup, theme);
    let block = boxed(model, Holder::Menu)
        .title_top(title)
        .padding(Padding::top(1));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let first = first_row(chosen, usize::from(inner.height));
    if !rows.is_empty() {
        let line = u16::try_from(chosen.saturating_sub(first)).unwrap_or(u16::MAX);
        let bar =
            Rect::new(inner.x, inner.y.saturating_add(line), inner.width, 1).intersection(inner);
        frame.buffer_mut().set_style(bar, theme.selected_row());
    }
    let total = lines.len();
    frame.render_widget(
        Paragraph::new(lines).scroll((u16::try_from(first).unwrap_or(u16::MAX), 0)),
        inner,
    );
    scrollbar(frame, inner, first, total, theme);
}

fn device_logs(frame: &mut Frame, area: Rect, model: &Model) {
    let reach = model.reach(Service::Logs);
    if let Some(sentence) = absent(reach, row(Service::Logs).word) {
        dim_line(frame, area, sentence, model.theme());
        return;
    }
    if !model.log_lines_shown() {
        return;
    }
    let Some((_, lines, following, scroll)) = model.device_logs() else {
        return;
    };
    let start = if following { 0 } else { scroll };
    let rows = lines.iter().map(|(nanoseconds, text)| {
        log_line(
            &devices::clock_of(*nanoseconds),
            None,
            text,
            usize::from(area.width),
            model.theme(),
        )
    });
    pane_rows(frame, area, rows, start, lines.len());
}

fn log_line(
    time: &str,
    device: Option<(&str, usize)>,
    text: &str,
    width: usize,
    theme: Theme,
) -> Line<'static> {
    let mut parts = vec![(format!("{time}  "), theme.dim())];
    parts.extend(device.map(|(name, pad)| (format!("{}  ", fit(name, pad)), theme.dim())));
    match level(text) {
        Some((start, end, role)) => parts.extend([
            (text[..start].to_string(), Style::new()),
            (text[start..end].to_string(), theme.role(role)),
            (text[end..].to_string(), Style::new()),
        ]),
        None => parts.push((text.to_string(), Style::new())),
    }
    fitted(parts, width)
}

fn level(text: &str) -> Option<(usize, usize, Role)> {
    let role = |word: &str| match word.to_lowercase().as_str() {
        "info" => Some(Role::Good),
        "warn" | "warning" => Some(Role::Warning),
        "error" => Some(Role::Bad),
        _ => None,
    };
    let mut start = 0;
    for token in text.split(' ') {
        let found = match token.strip_prefix("level=") {
            Some(word) => role(word).map(|role| (start + "level=".len(), word, role)),
            None if token.chars().all(|c| c.is_ascii_uppercase()) => {
                role(token).map(|role| (start, token, role))
            }
            None => None,
        };
        if let Some((at, word, role)) = found {
            return Some((at, at + word.len(), role));
        }
        start += token.len() + 1;
    }
    None
}

fn sync_cell(agreement: Agreement) -> (&'static str, String) {
    match agreement {
        Agreement::Unknown => ("—", "—".to_string()),
        Agreement::Failed => ("failed", "failed".to_string()),
        Agreement::InSync => ("in sync", "in sync".to_string()),
        Agreement::Missing(_) => ("drift", "drift".to_string()),
    }
}

fn selected_fetch_error(model: &Model) -> Option<&str> {
    model
        .config()
        .and_then(|(device, ..)| model.fetch_error(device))
}

fn fetch_failed(model: &Model, width: usize) -> Option<Line<'static>> {
    let words = selected_fetch_error(model)?;
    Some(Line::styled(
        fit(&format!("fetch failed: {words}"), width),
        model.theme().bad(),
    ))
}

fn config_pane(frame: &mut Frame, area: Rect, model: &Model) {
    let [note, header, rows_area] = config_layout(model, area);
    let width = usize::from(area.width);
    let failed = fetch_failed(model, width);
    if let Some(view) = model.intended_view() {
        intended_pane(frame, [header, rows_area], &view, failed, model.theme());
        return;
    }
    if let Some(words) = model.no_template() {
        frame.render_widget(Paragraph::new(fit(words, width)), note);
    }
    let Some((_, kept, lines, scroll)) = model.config() else {
        return;
    };
    let fetched = kept.map(|kept| {
        let said = format!(
            "fetched {}  {}",
            kept.fetched,
            counted(kept.lines.len(), "line")
        );
        Line::from(fit(&said, width))
    });
    let hint = || fitted(vec![(CONFIG_HINT.to_string(), model.theme().dim())], width);
    let first = fetched.or_else(|| failed.is_none().then(hint));
    let header_lines: Vec<Line> = first.into_iter().chain(failed).collect();
    frame.render_widget(Paragraph::new(header_lines), header);
    if kept.is_none() {
        return;
    }
    let rows = lines.iter().map(|line| Line::from(fit(line, width)));
    pane_rows(frame, rows_area, rows, scroll, lines.len());
}

fn config_layout(model: &Model, area: Rect) -> [Rect; 3] {
    let kept = model.config().is_some_and(|(_, kept, ..)| kept.is_some());
    let below = u16::from(kept && selected_fetch_error(model).is_some());
    let header = below
        + if model.intended_view().is_some() {
            2
        } else {
            1
        };
    Layout::vertical([
        Constraint::Length(u16::from(model.no_template().is_some())),
        Constraint::Length(header),
        Constraint::Fill(1),
    ])
    .areas(area)
}

fn intended_pane(
    frame: &mut Frame,
    [header, rows]: [Rect; 2],
    view: &IntendedView,
    failed: Option<Line<'static>>,
    theme: Theme,
) {
    let width = usize::from(header.width);
    if let Some(error) = &view.error {
        let words = error.lines().flat_map(|line| wrapped(line, width));
        let lines: Vec<Line> = std::iter::once(Line::from(INTENDED_ERROR))
            .chain(failed)
            .chain(words.map(Line::from))
            .collect();
        frame.render_widget(Paragraph::new(lines), header.union(rows));
        return;
    }
    let first = format!("intended {}  {}", view.since, counted(view.lines, "line"));
    let fetched = view
        .fetched
        .zip(view.missing)
        .map(|(fetched, missing)| match missing {
            0 => Line::from(fit(&format!("fetched {fetched}  none missing"), width)),
            missing => Line::from(fit(&format!("fetched {fetched}  {missing} missing"), width)),
        });
    let hint = || fitted(vec![(INTENDED_HINT.to_string(), theme.dim())], width);
    let second = fetched.or_else(|| failed.is_none().then(hint));
    let lines: Vec<Line> = [Line::from(fit(&first, width))]
        .into_iter()
        .chain(second)
        .chain(failed)
        .collect();
    frame.render_widget(Paragraph::new(lines), header);
    let shown = view.rows.iter().map(|(mark, line)| {
        let style = match mark {
            '+' => theme.good(),
            '-' => theme.bad(),
            _ => Style::new(),
        };
        Line::styled(
            format!("{mark}{}", cut_middle(line, width.saturating_sub(1))),
            style,
        )
    });
    pane_rows(frame, rows, shown, view.scroll, view.rows.len());
}

fn cut_middle(text: &str, width: usize) -> String {
    if text_width(text) <= width {
        return text.to_string();
    }
    let kept = width.saturating_sub(1);
    let start = fitting(text, kept / 2);
    let mut left = kept - text_width(start);
    let mut end = text.len();
    for (at, letter) in text.char_indices().rev() {
        let size = text_width(letter.encode_utf8(&mut [0; 4]));
        if size > left {
            break;
        }
        left -= size;
        end = at;
    }
    format!("{start}…{}", &text[end..])
}

pub(crate) fn header_and_rows(area: Rect) -> [Rect; 2] {
    Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area)
}

fn pane_rows<'a>(
    frame: &mut Frame,
    area: Rect,
    rows: impl Iterator<Item = Line<'a>>,
    start: usize,
    total: usize,
) {
    let shown: Vec<Line> = rows.skip(start).take(usize::from(area.height)).collect();
    rows_mark(frame, border_below(area), start, shown.len(), total);
    frame.render_widget(Paragraph::new(shown), area);
}

fn chooser(frame: &mut Frame, area: Rect, model: &Model, links: &mut Vec<Link>) {
    let theme = model.theme();
    let (popup, columns, rows) = chooser_layout(model, area);
    let block = boxed(model, Holder::Chooser).title_top(" environments found ");
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let first = table(
        frame,
        inner,
        &columns,
        rows,
        model.selected_stack(),
        true,
        theme,
    );
    let shown = header_and_rows(inner)[1].rows();
    for (index, row) in (first..model.stacks().len()).zip(shown) {
        if model.stacks()[index].kind != StackKind::Sonda {
            continue;
        }
        let url = sonda_place(model, index);
        let width = u16::try_from(text_width(&url)).unwrap_or(u16::MAX);
        let whole = (row.x..=row.right().saturating_sub(width))
            .find(|x| stands(frame.buffer_mut(), *x, row.y, &url));
        if let Some(x) = whole {
            underlined_link(frame, (x, row.y), &url, url.clone(), model, links);
        }
    }
}

fn sonda_place(model: &Model, index: usize) -> String {
    without_login(&model.sonda_address(index))
}

fn chooser_layout(model: &Model, area: Rect) -> (Rect, [Column; 4], Vec<TableRow>) {
    let theme = model.theme();
    let stacks = model.stacks();
    let places: Vec<String> = stacks
        .iter()
        .enumerate()
        .map(|(index, stack)| match (stack.kind, &stack.refused) {
            (StackKind::Sonda, _) => sonda_place(model, index),
            (_, Some(reason)) => reason.clone(),
            (_, None) => stack.path.display().to_string(),
        })
        .collect();
    let name_width = stacks
        .iter()
        .map(|stack| text_width(&stack.name))
        .max()
        .unwrap_or(0);
    let listed = || stacks.iter().filter(|stack| stack.kind != StackKind::Sonda);
    let kind_width = listed()
        .map(|stack| kind_text(stack.kind).len())
        .max()
        .unwrap_or(0);
    let state_width = state_width(
        model,
        (0..stacks.len()).filter(|index| stacks[*index].kind != StackKind::Sonda),
    );
    let place_width = places
        .iter()
        .map(|place| text_width(place))
        .max()
        .unwrap_or(0);
    let columns = [
        column("NAME", name_width.max("NAME".len())),
        column("KIND", kind_width.max("KIND".len())),
        Column {
            grow: true,
            ..column("PLACE", place_width)
        },
        column("STATE", state_width.max("STATE".len())),
    ];
    let inside =
        columns.iter().map(|column| column.width + 2).sum::<usize>() + OPENS_WIDTH + GROW_SPARE;
    let width = u16::try_from(inside + 2)
        .unwrap_or(u16::MAX)
        .min(area.width);
    let place_room = grow_room(
        &columns,
        OPENS_WIDTH,
        usize::from(width.saturating_sub(BORDERS)),
    );
    let rows: Vec<TableRow> = stacks
        .iter()
        .zip(places)
        .enumerate()
        .map(|(index, (stack, place))| {
            let name = Line::styled(stack.name.clone(), theme.heading());
            let cells = if stack.kind == StackKind::Sonda {
                vec![name, Line::default(), Line::from(place)]
            } else {
                let place = match stack.refused {
                    Some(_) => place,
                    None => cut_middle(&place, place_room),
                };
                vec![
                    name,
                    Line::styled(kind_text(stack.kind), theme.dim()),
                    Line::from(place),
                    Line::from(stack_marked(model.stack_state(index), theme)),
                ]
            };
            TableRow {
                failed: model.failed(&Target::Stack(index)),
                opens: stack.refused.is_none(),
                ..table_row(cells)
            }
        })
        .collect();
    let height = u16::try_from(rows.len() + 3)
        .unwrap_or(u16::MAX)
        .min(area.height);
    let popup = Rect {
        x: area.x + (area.width - width) / 2,
        width,
        height,
        ..area
    };
    (popup, columns, rows)
}

fn run_end(run: &Run, theme: Theme) -> (String, Style) {
    let (end, role) = run_end_role(run);
    (end, role.map_or(theme.accent(), |role| theme.role(role)))
}

fn run_end_role(run: &Run) -> (String, Option<Role>) {
    match run.state {
        RunState::Running => ("running".to_string(), None),
        RunState::Stopping => ("stopping".to_string(), Some(Role::Warning)),
        RunState::Ended(End::Exited(0)) => ("exit 0".to_string(), Some(Role::Good)),
        RunState::Ended(End::Exited(code)) => (format!("exit {code}"), Some(Role::Bad)),
        RunState::Ended(End::Stopped) => ("stopped".to_string(), Some(Role::Warning)),
        RunState::Ended(End::NotStopped { .. }) => ("not stopped".to_string(), Some(Role::Bad)),
        RunState::NotRun => ("not run".to_string(), Some(Role::Warning)),
    }
}

fn run_title(model: &Model, before_hint: usize) -> Vec<Span<'static>> {
    let dim = model.theme().dim();
    let Some(run) = model.run() else {
        if model.untested().is_empty() {
            return vec![Span::styled(NOTHING_RAN, dim)];
        }
        let room = before_hint.saturating_sub(" run  none  ".len());
        let untested = cut_words(&model.untested().join("; "), room, Keep::Start);
        return vec![
            Span::styled(" run  none  ", dim),
            Span::styled(untested, model.theme().warning()),
        ];
    };
    let (end, style) = run_end(run, model.theme());
    let state = match (run.state, run.ended) {
        (RunState::Stopping | RunState::NotRun, _) => end,
        (_, Some(ended)) => {
            let took = ended.saturating_duration_since(run.started).as_secs();
            format!("{end}  {took}s")
        }
        (_, None) => format!("{end} {}s", seconds(model, run.started)),
    };
    let room = before_hint.saturating_sub(" run  ".len() + "  ".len() + state.chars().count() + 1);
    let words = cut_words(&run.words, room, Keep::Start);
    vec![
        Span::styled(" run  ", dim),
        Span::raw(format!("{words}  ")),
        Span::styled(state, style),
    ]
}

const NOTHING_RAN: &str = " run  no action has run yet · a actions";

fn esc_folds(model: &Model) -> bool {
    !model.popup() && open_box(model).is_none()
}

fn run_line(frame: &mut Frame, area: Rect, model: &Model) {
    let opens = model.run().is_some() || !model.untested().is_empty();
    let hint = match (model.run_pane(), opens) {
        _ if model.chooser() => Line::raw(""),
        (true, _) if !esc_folds(model) => Line::raw(""),
        (true, _) => hints_line(&[keymap::FOLDS], model.theme()),
        (false, true) => hints_line(&[keymap::OPENS_PANE], model.theme()),
        (false, false) => Line::raw(""),
    };
    let before_hint = usize::from(area.width).saturating_sub(hint.width() + 1);
    frame.render_widget(
        Paragraph::new(Line::from(run_title(model, before_hint))),
        area,
    );
    right(frame, area, hint, 1);
}

fn run_pane(frame: &mut Frame, area: Rect, model: &Model) {
    let hint = if esc_folds(model) {
        title_hint(keymap::FOLDS, model.theme())
    } else {
        Line::raw("")
    };
    let before_hint = usize::from(area.width).saturating_sub(hint.width() + 2);
    let mut title = run_title(model, before_hint);
    title.push(Span::raw(" "));
    let block = boxed(model, Holder::Run)
        .title_top(Line::from(title))
        .title_top(hint);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let Some(run) = model.run() else {
        return;
    };
    if model.focus() == Focus::Run {
        let rows = run_all_rows(model, usize::from(inner.width));
        pane_rows(
            frame,
            inner,
            rows.iter().cloned(),
            model.run_scroll(),
            rows.len(),
        );
        return;
    }
    let lines = run_rows(
        run,
        usize::from(inner.width),
        usize::from(inner.height),
        model.theme(),
    );
    frame.render_widget(Paragraph::new(lines), inner);
}

fn run_all_rows(model: &Model, width: usize) -> Rc<[Line<'static>]> {
    let theme = model.theme();
    model
        .run_rows(width, |run, width| {
            let output = run
                .lines
                .iter()
                .flat_map(|line| line_rows(line, width, theme));
            command_lines(run, width, theme)
                .into_iter()
                .chain(output)
                .collect()
        })
        .unwrap_or_default()
}

fn command_lines(run: &Run, width: usize, theme: Theme) -> Vec<Line<'static>> {
    command_rows(run, width)
        .into_iter()
        .map(|row| Line::styled(row, theme.dim()))
        .collect()
}

fn line_rows(
    line: &str,
    width: usize,
    theme: Theme,
) -> impl DoubleEndedIterator<Item = Line<'static>> {
    let style = if line.starts_with("nobs:") {
        theme.bad()
    } else {
        Style::new()
    };
    wrapped(line, width)
        .into_iter()
        .map(move |row| Line::styled(row, style))
}

fn run_rows(run: &Run, width: usize, height: usize, theme: Theme) -> Vec<Line<'static>> {
    let command = command_lines(run, width, theme);
    let last = run
        .lines
        .last()
        .map_or(0, |line| wrapped(line, width).len());
    let mut lines = if command.len() + last <= height {
        command
    } else {
        Vec::new()
    };
    let room = height.saturating_sub(lines.len());
    let mut tail: Vec<Line> = Vec::new();
    for line in run.lines.iter().rev() {
        if tail.len() >= room {
            break;
        }
        tail.extend(line_rows(line, width, theme).rev());
    }
    tail.truncate(room);
    tail.reverse();
    lines.extend(tail);
    lines
}

fn command_rows(run: &Run, width: usize) -> Vec<String> {
    wrapped(&format!("$ nobs {}", run.command), width)
}

fn lab(frame: &mut Frame, area: Rect, model: &Model) {
    let wide = area.width >= WIDE;
    let [left, right] = device_panes(model, area);
    let chapters = model.chapters();
    let [top, bottom] = lab_panes(model, left);
    node_list(frame, top, model, wide);
    if model.has_chapters_box() {
        let selected = model.selected_chapter();
        let block =
            boxed(model, Holder::Chapters).title_top(format!(" chapters {} ", chapters.len()));
        stack_list(
            frame,
            bottom,
            model,
            block,
            &chapters,
            selected,
            Target::Chapter,
        );
    }
    lab_overview(frame, right, model);
}

fn lab_panes(model: &Model, left: Rect) -> [Rect; 2] {
    let chapters_height = if model.has_chapters_box() {
        u16::try_from(model.chapters().len() + 2).unwrap_or(u16::MAX)
    } else {
        0
    };
    Layout::vertical([
        Constraint::Min(NODES_LEAST),
        Constraint::Length(chapters_height),
    ])
    .areas(left)
}

fn node_list(frame: &mut Frame, area: Rect, model: &Model, wide: bool) {
    let rows = model.nodes();
    let block = boxed(model, Holder::Nodes).title_top(format!(" nodes {} ", rows.len()));
    let theme = model.theme();
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = |texts: Vec<&str>| {
        texts
            .iter()
            .map(|text| text_width(text))
            .max()
            .unwrap_or(0)
            .max(4)
    };
    let states: Vec<&str> = rows.iter().map(|row| node_state(model, row)).collect();
    let kind_width = width(rows.iter().map(|row| row.kind.as_str()).collect());
    let state_width = states
        .iter()
        .map(|state| text_width(state) + MARK_WIDTH)
        .max()
        .unwrap_or(0)
        .max("STATE".len());
    let name_width = width(rows.iter().map(|row| row.name.as_str()).collect());
    let mut columns = vec![Column {
        grow: true,
        ..column("NAME", name_width)
    }];
    if wide {
        columns.push(Column {
            cramped: Cramped::Leaves(0),
            ..column("KIND", kind_width)
        });
    }
    columns.push(Column {
        cramped: Cramped::Narrows,
        ..column("STATE", state_width)
    });
    let lines = rows
        .iter()
        .zip(states)
        .map(|(row, state)| {
            let mut cells = vec![Line::from(row.name.clone())];
            if wide {
                cells.push(Line::from(row.kind.clone()));
            }
            cells.push(Line::from(theme.marked(state, state.to_string())));
            table_row(cells)
        })
        .collect();
    let on_tabs = model.focus() == Focus::Tabs;
    table(
        frame,
        inner,
        &columns,
        lines,
        model.node_row(),
        on_tabs,
        theme,
    );
}

fn lab_overview(frame: &mut Frame, area: Rect, model: &Model) {
    let block = boxed(model, Holder::Overview);
    let Some(title) = overview_title(model) else {
        frame.render_widget(block, area);
        return;
    };
    frame.render_widget(block.title_top(format!(" {title} ")), area);
    let [tab_row, content] = tab_content(area);
    frame.render_widget(
        Paragraph::new(tab_line(
            &[Tab::Overview],
            Tab::Overview,
            true,
            usize::from(tab_row.width),
            model.theme(),
            |_| None,
        )),
        tab_row,
    );
    let lines = lab_lines(
        model,
        usize::from(content.width),
        usize::from(content.height),
    );
    let (room, total) = (usize::from(content.height), lines.len());
    let first = model.lab_scroll().min(total.saturating_sub(room));
    let shown: Vec<Line> = lines.into_iter().skip(first).collect();
    frame.render_widget(Paragraph::new(shown), content);
    rows_mark(frame, border_below(content), first, room, total);
}

fn overview_title(model: &Model) -> Option<String> {
    match model.selected_chapter() {
        Some(chapter) => Some(model.stacks()[chapter].name.clone()),
        None if model.has_chapters_box() => None,
        None => model.lab_name(),
    }
}

pub(crate) fn lab_overflow(model: &Model, area: Rect) -> usize {
    if overview_title(model).is_none() {
        return 0;
    }
    let (_, [_, _, _, body, _, _]) = regions(model, area);
    let content = device_content(model, body);
    lab_lines(
        model,
        usize::from(content.width),
        usize::from(content.height),
    )
    .len()
    .saturating_sub(usize::from(content.height))
}

fn files_text(files: Option<&Rendered>) -> String {
    match files {
        None => "?".to_string(),
        Some(Rendered::NotRendered) => "not rendered".to_string(),
        Some(Rendered::AsRendered) => "as rendered".to_string(),
        Some(Rendered::Differ { count, of }) => format!("{count} of {of} differ"),
        Some(Rendered::Error(text)) => format!("error: {text}"),
    }
}

fn lab_lines(model: &Model, width: usize, height: usize) -> Vec<Line<'static>> {
    let chapter = model.selected_chapter();
    let lab = model.located();
    let theme = model.theme();
    let heading = theme.heading();
    let section = |title: &str, count: Option<String>| {
        let mut pieces = vec![vec![(title.to_string(), heading)]];
        pieces.extend(count.map(|count| vec![(count, bold(theme, false))]));
        whole_parts(pieces, "   ", width)
    };
    let fact = |label: &str, value: String| {
        fitted(
            vec![
                (format!("{label:<8}  "), theme.dim()),
                (value, Style::new()),
            ],
            width,
        )
    };
    let mut lines = vec![section(
        if chapter.is_some() { "Chapter" } else { "Lab" },
        None,
    )];
    lines.push(fact("topology", topology_text(model)));
    lines.extend(
        lab.and_then(Located::project)
            .map(|project| fact("project", project.to_string())),
    );
    if model.nodes_from() == Some(Nodes::Project) {
        lines.push(fact("files", files_text(model.files())));
    }
    let nodes = model.nodes();
    let running = nodes
        .iter()
        .filter(|node| node.state.as_deref() == Some("running"))
        .count();
    let count = if model.nodes_ok() {
        format!("{running} of {} running", nodes.len())
    } else {
        "?".to_string()
    };
    lines.push(Line::raw(""));
    lines.push(section("Nodes", Some(count)));
    let name_width = nodes
        .iter()
        .map(|node| text_width(&node.name))
        .max()
        .unwrap_or(0);
    let kind_width = nodes
        .iter()
        .map(|node| text_width(&node.kind))
        .max()
        .unwrap_or(0);
    for node in nodes {
        let word = node_state(model, node);
        let mut parts = marked_parts(theme, word, String::new());
        parts.push((format!("{}  ", fit(&node.name, name_width)), Style::new()));
        parts.push((format!("{}  ", fit(&node.kind, kind_width)), theme.dim()));
        parts.push((word.to_string(), theme.role(state(word).role)));
        let line = fitted(parts, width);
        lines.push(if model.nodes_ok() && word != "running" {
            row_style(
                line,
                u16::try_from(width).unwrap_or(u16::MAX),
                theme.attention(Role::Warning),
            )
        } else {
            line
        });
    }
    if let Some(chapter) = chapter {
        let count = match model.stack_state(chapter) {
            StackState::Up { running, total } => format!("{running} of {total} running"),
            StackState::Down { total } => format!("0 of {total} running"),
            StackState::Unknown | StackState::Failed | StackState::Refused => "?".to_string(),
        };
        lines.push(Line::raw(""));
        lines.push(section("Services", Some(count)));
    }
    lines.push(Line::raw(""));
    let title = LAST_RUN;
    let target = chapter.map_or(Target::Lab, Target::Chapter);
    lines.push(match model.run().filter(|run| run.target == target) {
        Some(run) => {
            let (end, role) = run_end_role(run);
            let room = width.saturating_sub(title.len() + 3 + chip_width(&end) + 2);
            let words = cut_words(&run.words, room, Keep::Start);
            Line::from(vec![
                Span::styled(title, heading),
                Span::raw(format!("   {words}  ")),
                chip(&end, role.map_or(theme.filled(), |role| theme.chip(role))),
            ])
        }
        None => Line::from(vec![
            Span::styled(title, heading),
            Span::styled("   none", theme.dim()),
        ]),
    });
    drop_blank_rows(std::slice::from_mut(&mut lines), height);
    lines
}

const LAST_RUN: &str = "Last run";

fn node_state<'a>(model: &Model, node: &'a NodeRow) -> &'a str {
    match node.state.as_deref() {
        _ if !model.nodes_ok() => "?",
        None => "absent",
        Some(state) => state,
    }
}

#[cfg(test)]
pub(crate) fn key_line(model: &Model, width: usize) -> Vec<String> {
    key_lines(model, width)
        .iter()
        .map(Line::to_string)
        .collect()
}

fn key_lines(model: &Model, width: usize) -> Vec<Line<'static>> {
    let theme = model.theme();
    let refused = model.notice().is_some() && model.open_question().is_none();
    if let Some(open) = open_box(model).filter(|_| !refused) {
        return vec![whole_hints(&open.keys, width, theme)];
    }
    if let Some(entry) = model.login_entry() {
        let (label, text, next) = match entry {
            LoginEntry::User { text, next } => {
                ("user for the devices".to_string(), text.to_string(), next)
            }
            LoginEntry::Password { user, dots, next } => {
                (format!("password for {user}"), "•".repeat(dots), next)
            }
        };
        let keys = if next {
            keymap::NEXT_ENTRY
        } else {
            keymap::LAST_ENTRY
        };
        return entry_line(&label, &text, keys, width, theme);
    }
    if let Some((device, text)) = model.entry() {
        let label = format!("run on {device}");
        return entry_line(&label, text, keymap::LAST_ENTRY, width, theme);
    }
    if let Some(text) = model.typed_filter() {
        return entry_line("filter", text, keymap::FILTER_ENTRY, width, theme);
    }
    if let Some(notice) = model.notice() {
        return wrapped(&format!(" {notice}"), width)
            .into_iter()
            .map(Line::from)
            .collect();
    }
    let (mut hints, ending) = key_hints(model, width >= usize::from(WIDE));
    let wide = |hints: &[String]| {
        hints
            .iter()
            .map(|hint| hint.chars().count() + 2)
            .sum::<usize>()
    };
    while !hints.is_empty() && wide(&hints) + wide(&ending) > width + 1 {
        hints.pop();
    }
    hints.extend(ending);
    vec![whole_hints(&hints, width, theme)]
}

const QUESTION_MOST: u16 = 80;

struct OpenBox<'a> {
    title: &'static str,
    text: Vec<Line<'static>>,
    command: Option<&'a str>,
    keys: Vec<String>,
}

fn open_box(model: &Model) -> Option<OpenBox<'_>> {
    let theme = model.theme();
    if let Some((text, command)) = model.open_question() {
        let text = text
            .split('\n')
            .map(|line| match line.strip_suffix("y/n") {
                Some(text) => Line::from(vec![
                    Span::raw(text.to_string()),
                    Span::styled("y/n", theme.key()),
                ]),
                None => Line::from(line.to_string()),
            })
            .collect();
        return Some(OpenBox {
            title: " question ",
            text,
            command,
            keys: keymap::QUESTION_LINE.map(Hint::text).to_vec(),
        });
    }
    model.flap_form().map(|form| OpenBox {
        title: " flap ",
        text: vec![flap_text(form, theme)],
        command: None,
        keys: keymap::flap_line(form.picks()),
    })
}

fn wrapped_line(line: &Line, width: usize) -> Vec<Line<'static>> {
    let mut letters = line
        .spans
        .iter()
        .flat_map(|span| span.content.chars().map(|letter| (letter, span.style)));
    let mut style_of = |shown: char| {
        letters
            .find(|(letter, _)| *letter == shown || (*letter == NO_BREAK && shown == ' '))
            .map_or(Style::new(), |(_, style)| style)
    };
    wrapped(&line.to_string(), width)
        .iter()
        .map(|row| {
            let mut spans: Vec<Span> = Vec::new();
            for shown in row.chars() {
                let style = style_of(shown);
                match spans.last_mut().filter(|span| span.style == style) {
                    Some(span) => span.content.to_mut().push(shown),
                    None => spans.push(Span::styled(shown.to_string(), style)),
                }
            }
            Line::from(spans)
        })
        .collect()
}

fn draw_open_box(frame: &mut Frame, area: Rect, model: &Model, open: OpenBox) {
    let theme = model.theme();
    let most = area.width.saturating_sub(4).min(QUESTION_MOST);
    let width = usize::from(most.saturating_sub(BORDERS + 1));
    let room = usize::from(area.height.saturating_sub(BORDERS));
    let mut lines: Vec<Line> = open
        .text
        .iter()
        .flat_map(|line| wrapped_line(line, width))
        .collect();
    if lines.len() > room {
        lines.truncate(room);
        let mut last = lines.pop().unwrap_or_default();
        last.push_span("…");
        lines.push(cut_line(last, width));
    }
    let command = open
        .command
        .map_or(Vec::new(), |command| wrapped(command, width));
    if lines.len() + command.len() <= room {
        lines.extend(
            command
                .into_iter()
                .map(|row| Line::styled(row, theme.dim())),
        );
    }
    let longest = lines.iter().map(Line::width).max().unwrap_or(0);
    let popup = centred(
        area,
        u16::try_from(longest + 4).unwrap_or(u16::MAX).min(most),
        u16::try_from(lines.len() + usize::from(BORDERS))
            .unwrap_or(u16::MAX)
            .min(area.height),
    );
    clear(frame, popup, theme);
    let block = boxed(model, Holder::Question)
        .title_top(open.title)
        .padding(Padding::left(1));
    frame.render_widget(Paragraph::new(lines).block(block), popup);
}

fn key_hints(model: &Model, wide: bool) -> (Vec<String>, Vec<String>) {
    if model.help() {
        return (keymap::help_line(model), Vec::new());
    }
    if model.menu().is_some() {
        return (keymap::MENU_LINE.map(Hint::text).to_vec(), Vec::new());
    }
    let texts = |rows: &[keymap::Row]| -> Vec<String> {
        rows.iter().filter_map(keymap::Row::line_text).collect()
    };
    let mut hints = texts(&keymap::rows(Place::of(model), model, wide));
    let ending = texts(&keymap::ending(model));
    hints.truncate(hints.len() - ending.len());
    if model.focus() != Focus::Run {
        hints.sort_by_key(|hint| {
            !matches!(hint.split(' ').next(), Some("Tab" | "[" | "Enter" | "Esc"))
        });
    }
    hints.truncate(BOTTOM_HINTS - ending.len());
    (hints, ending)
}

const BOTTOM_HINTS: usize = 6;

fn help_now(model: &Model, rows: usize) -> Vec<String> {
    let table = keymap::rows(Place::of(model), model, true);
    let texts = |group: Group| -> Vec<String> {
        table
            .iter()
            .filter(|row| row.group() == group)
            .filter_map(keymap::Row::help_text)
            .collect()
    };
    let mut lines = Vec::new();
    for (name, group) in [("move", Group::Move), ("open", Group::Open)] {
        let items = texts(group);
        if !items.is_empty() {
            lines.push(name.to_string());
            lines.extend(items.iter().map(|item| format!("  {item}")));
        }
    }
    let mut acts = texts(Group::Act);
    if !acts.is_empty() {
        lines.push("act".to_string());
        let room = rows.min(HELP_NOW_LINES).saturating_sub(lines.len());
        if acts.len() > room {
            acts.truncate(room.saturating_sub(1));
            acts.push("a all actions".to_string());
        }
        lines.extend(acts.iter().map(|item| format!("  {item}")));
    }
    lines
}

const HELP_NOW_LINES: usize = 15;

#[cfg(test)]
pub(crate) fn help_text(model: &Model) -> Vec<String> {
    if !model.help_all() {
        return help_now(model, HELP_NOW_LINES);
    }
    help_entries(model)
        .into_iter()
        .map(|(key, words)| format!("{key}  {words}"))
        .collect()
}

pub(crate) fn whole_hints(hints: &[String], width: usize, theme: Theme) -> Line<'static> {
    let mut line = Line::default();
    for hint in hints {
        if !push_whole(&mut line, hint, width, theme) {
            break;
        }
    }
    line
}

fn push_whole(line: &mut Line<'static>, hint: &str, width: usize, theme: Theme) -> bool {
    let used = line.width();
    let gap = if used == 0 { " " } else { "  " };
    if used + gap.len() + text_width(hint) > width {
        return false;
    }
    line.push_span(Span::raw(gap));
    line.spans.extend(hint_spans(hint, theme));
    true
}

fn hint_spans(hint: &str, theme: Theme) -> [Span<'static>; 2] {
    let mut words = hint.split(' ');
    let first = words.next().unwrap_or_default();
    let mut end = first.len();
    if first.chars().count() == 1 {
        for word in words.take_while(|word| word.chars().count() == 1) {
            end += 1 + word.len();
        }
    }
    let (key, label) = hint.split_at(end);
    [
        Span::styled(key.to_string(), theme.key()),
        Span::styled(label.to_string(), theme.key_label()),
    ]
}

fn hints_line(hints: &[Hint], theme: Theme) -> Line<'static> {
    let mut spans = Vec::new();
    for (index, hint) in hints.iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw("  "));
        }
        spans.extend(hint_spans(&hint.text(), theme));
    }
    Line::from(spans)
}

fn title_hint(hint: Hint, theme: Theme) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    spans.extend(hint_spans(&hint.text(), theme));
    spans.push(Span::raw(" "));
    Line::from(spans).right_aligned()
}

fn entry_line(
    label: &str,
    text: &str,
    keys: [Hint; 2],
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    let mut rows: Vec<Line<'static>> = wrapped(&format!(" {label}: {text}"), width)
        .into_iter()
        .map(Line::from)
        .collect();
    for hint in keys.map(Hint::text) {
        let fits = rows
            .last_mut()
            .is_some_and(|row| push_whole(row, &hint, width, theme));
        if !fits {
            let mut row = Line::default();
            push_whole(&mut row, &hint, width, theme);
            rows.push(row);
        }
    }
    rows
}

fn flap_text(form: &FlapForm, theme: Theme) -> Line<'static> {
    let [(interface, on_interface), (down, on_down), (times, on_times)] = form.fields();
    let field = |text: &str, chosen: bool| {
        let style = if chosen {
            theme.selected_row()
        } else {
            theme.key()
        };
        Span::styled(format!("[{text}]"), style)
    };
    let interface = if form.picks() {
        field(interface, on_interface)
    } else {
        Span::raw(interface.to_string())
    };
    Line::from(vec![
        Span::raw("Flap "),
        interface,
        Span::raw(format!(" on {}: down for ", form.device())),
        field(down, on_down),
        Span::raw(" seconds, "),
        field(times, on_times),
        Span::raw(" times"),
    ])
}

pub(crate) fn help_entries(model: &Model) -> Vec<(String, &'static str)> {
    keymap::full_help(model, switch_keys(model))
}

struct HelpLayout {
    entries: Vec<(String, &'static str)>,
    notes: Vec<&'static str>,
    popup: Rect,
    inner: Rect,
    rows: u16,
    room: u16,
    note_rows: u16,
    note_row: u16,
}

fn help_layout(model: &Model, body: Rect) -> HelpLayout {
    let entries = help_entries(model);
    let mut notes: Vec<&str> = keymap::help_note(model.workbench())
        .filter(|(_, needs)| model.has(needs))
        .map(|(note, _)| note)
        .into_iter()
        .collect();
    notes.insert(0, keymap::HELP_PAGE);
    if model.run_drawn() {
        notes.push(keymap::HELP_RUN);
    }
    notes.push(keymap::HELP_MARK);
    let width = body.width.saturating_sub(4);
    let note_rows = notes
        .iter()
        .map(|note| {
            let note = u16::try_from(note.chars().count()).unwrap_or(u16::MAX);
            note.div_ceil(width.saturating_sub(2).max(1)).max(1)
        })
        .sum();
    let rows = u16::try_from(entries.len().div_ceil(2)).unwrap_or(u16::MAX);
    let note_height = note_rows + 1;
    let fits = rows + note_rows + 2 <= body.height;
    let height = body.height.min(rows + 2 + note_height);
    let popup = centred(body, width, height);
    let inner = Block::bordered().inner(popup);
    let (room, note_row) = if fits {
        let note_row = (rows + 1)
            .min(inner.height.saturating_sub(note_rows))
            .max(rows);
        (rows, note_row)
    } else {
        let room = inner.height.saturating_sub(note_rows);
        (room, room)
    };
    HelpLayout {
        entries,
        notes,
        popup,
        inner,
        rows,
        room,
        note_rows,
        note_row,
    }
}

pub(crate) fn help_overflow(model: &Model, area: Rect) -> usize {
    if !model.help() {
        return 0;
    }
    let (_, [_, _, _, body, bottom, _]) = regions(model, area);
    let layout = help_layout(model, body.union(bottom));
    usize::from(layout.rows - layout.room)
}

fn help(frame: &mut Frame, area: Rect, model: &Model) {
    let title = if model.chooser() {
        " keys  chooser ".to_string()
    } else {
        format!(" keys  {} workbench ", model.workbench().title(true))
    };
    if !model.help_all() {
        let lines = help_now(model, usize::from(area.height.saturating_sub(2)));
        let padded = lines.len() + 3 <= usize::from(area.height);
        let longest = lines.iter().map(|line| line.chars().count()).max();
        let width = u16::try_from(longest.unwrap_or(0) + 4)
            .unwrap_or(u16::MAX)
            .max(36)
            .min(area.width);
        let height = u16::try_from(lines.len() + 2 + usize::from(padded))
            .unwrap_or(u16::MAX)
            .min(area.height);
        let popup = centred(area, width, height);
        clear(frame, area, model.theme());
        let mut block = boxed(model, Holder::Keys)
            .title_top(title)
            .padding(Padding::top(u16::from(padded)));
        if !model.chooser() {
            block = block.title_bottom(
                Line::from(format!(" {} workbench ", switch_keys(model))).right_aligned(),
            );
        }
        let inner = block.inner(popup);
        frame.render_widget(block, popup);
        let theme = model.theme();
        let lines: Vec<Line> = lines
            .iter()
            .map(|line| match line.strip_prefix("  ") {
                Some(hint) => {
                    let mut spans = vec![Span::raw("  ")];
                    spans.extend(hint_spans(hint, theme));
                    Line::from(spans)
                }
                None => Line::styled(line.clone(), theme.heading()),
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
        return;
    }
    let HelpLayout {
        entries,
        notes,
        popup,
        inner,
        rows,
        room,
        note_rows,
        note_row,
    } = help_layout(model, area);
    clear(frame, area, model.theme());
    let block = boxed(model, Holder::Keys).title_top(title);
    frame.render_widget(block, popup);
    let column = |x: u16, y: u16, width: u16, height: u16| {
        Rect::new(inner.x + x, inner.y + y, width, height).intersection(inner)
    };
    let top = u16::try_from(model.help_scroll())
        .unwrap_or(u16::MAX)
        .min(rows - room);
    rows_mark(
        frame,
        border_below(inner),
        usize::from(top),
        usize::from(room),
        usize::from(rows),
    );
    let (first, second) = entries.split_at(usize::from(rows));
    let middle = inner.width / 2;
    frame.render_widget(
        Paragraph::new(help_column(first, model.theme())).scroll((top, 0)),
        column(0, 0, middle, room),
    );
    frame.render_widget(
        Paragraph::new(help_column(second, model.theme())).scroll((top, 0)),
        column(middle, 0, inner.width - middle, room),
    );
    frame.render_widget(
        Paragraph::new(notes.join("\n")).wrap(Wrap { trim: false }),
        column(0, note_row, inner.width, note_rows),
    );
}

fn help_column(entries: &[(String, &str)], theme: Theme) -> Vec<Line<'static>> {
    let key_width = entries
        .iter()
        .map(|(key, _)| key.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    entries
        .iter()
        .map(|(key, meaning)| {
            Line::from(vec![
                Span::styled(format!("{key:<key_width$}"), theme.key()),
                Span::raw(meaning.to_string()),
            ])
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::ops::RangeInclusive;
    use std::path::{Path, PathBuf};
    use std::time::UNIX_EPOCH;

    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use nobs_core::device::Syntax;
    use nobs_core::locate::locate;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::style::Color;
    use ratatui::Terminal;

    use super::*;
    use crate::actions::{self, ACTIONS};
    use crate::book::NodeRow;
    use crate::data;
    use crate::keymap::Answer;
    use crate::shell::tests::{
        alert, answer_to, book_model, code, compare, defined, devices_model, devices_model_of,
        environment_located, every_key, every_service_up, filtered, fixture,
        from_the_source_service, lab_devices_model, lab_devices_that_ask, listing, more_states,
        nodes_model, opened_among, peer_samples, pick_stack, refused_stack, rename, row,
        sonda_rows, sonda_stack, sonda_tab, sonda_that_asks, stack, start,
        with_an_error_and_the_run_pane, Scene, REASON,
    };
    use crate::shell::{handle, stacks, Command, Stack, Start, Update, DEVICE_TABS, WORKBENCHES};
    use crate::theme::{Depth, Mark};

    #[test]
    fn the_state_cells_read_words_and_an_empty_cell_is_a_dim_dash_without_a_hollow_dot() {
        use crate::devices::Health;
        let health = [Health::Ok, Health::Warn, Health::Down, Health::Unknown].map(Health::text);
        let sync = [
            Agreement::InSync,
            Agreement::Missing(1),
            Agreement::Missing(123_456),
            Agreement::Failed,
        ]
        .map(|agreement| sync_cell(agreement).1);

        assert_eq!(health, ["ok", "degraded", "down", "unknown"]);
        assert_eq!(sync, ["in sync", "drift", "drift", "failed"]);
        for word in ["ok", "degraded", "down", "in sync", "drift", "failed"] {
            assert_ne!(state(word).mark, Mark::Hollow, "{word}");
        }
        let (word, text) = sync_cell(Agreement::Failed);
        assert_eq!(theme().marked(word, text)[1].style, theme().bad());
        for empty in [Health::NoSessions.text(), sync_cell(Agreement::Unknown).0] {
            assert_eq!(
                theme().marked(empty, empty),
                [Span::styled("—", theme().dim())]
            );
        }

        let rows = drawn(&mut devices_model(environment_located("infrahub")), 100, 30);
        let srl2 = rows.iter().find(|row| row.contains(" srl2 ")).unwrap();
        assert!(srl2.contains("○ unknown —"), "{srl2}");
        assert!(!srl2.contains("○ —"), "{srl2}");
    }

    #[test]
    fn a_tab_with_a_count_shows_it_after_its_title() {
        let line = tab_line(
            &[Tab::Overview, Tab::Interfaces, Tab::Timeline],
            Tab::Interfaces,
            true,
            80,
            theme(),
            |tab| (tab == Tab::Interfaces).then_some(8),
        );

        assert_eq!(line.to_string(), "Overview   Interfaces 8   Timeline");
        assert_eq!(line.spans[2].style, theme().open_tab());
        assert_eq!(line.spans[0].style, theme().dim());
        let narrow = tab_line(
            &[Tab::Overview, Tab::Interfaces, Tab::Timeline],
            Tab::Interfaces,
            true,
            32,
            theme(),
            |tab| (tab == Tab::Interfaces).then_some(8),
        );
        assert_eq!(narrow.to_string(), "Overview   Interfaces   Timeline");
        let badged = tab_line(
            &[Tab::Overview, Tab::Interfaces],
            Tab::Overview,
            true,
            80,
            theme(),
            |tab| (tab == Tab::Interfaces).then_some(8),
        );
        assert_eq!(badged.spans[3], Span::styled(" 8", theme().count()));
        let plain = tab_line(
            &[Tab::Overview, Tab::Interfaces],
            Tab::Overview,
            true,
            80,
            theme().with_ascii(true),
            |_| None,
        );
        assert_eq!(plain.to_string(), "[Overview]  Interfaces");
        let bare = Theme::new(Depth::NoColor);
        let plain = tab_line(&[Tab::Overview], Tab::Overview, true, 80, bare, |_| None);
        assert_eq!(plain.to_string(), "[Overview]");
    }

    fn theme() -> Theme {
        Theme::new(Depth::Ansi16)
    }

    fn tab_text(tabs: &[Tab], open: Tab) -> String {
        tab_line(tabs, open, false, 35, theme(), |_| None)
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    #[test]
    fn a_log_row_pads_the_device_name_between_the_time_and_the_text() {
        let theme = Theme::new(Depth::Ansi16);
        let line = super::log_line("13:42:03", Some(("srl1", 6)), "up", 24, theme);
        assert_eq!(line.to_string(), "13:42:03  srl1    up");
        assert_eq!(line.spans[1].style, theme.dim());
        let line = super::log_line("13:42:03", None, "up", 12, theme);
        assert_eq!(line.to_string(), "13:42:03  up");
    }

    #[test]
    fn a_wide_grid_value_keeps_the_next_column_aligned() {
        let theme = Theme::new(Depth::NoColor);
        let fact = |label, value: &str| (label, vec![(value.to_string(), Style::new())]);
        let grid = vec![
            vec![fact("name", "日本語"), fact("kind", "a")],
            vec![fact("name", "🚀🚀 up"), fact("kind", "b")],
            vec![fact("name", "plain"), fact("kind", "c")],
        ];
        let starts: Vec<usize> = grid_lines(&grid, 80, theme, false)
            .iter()
            .map(|line| {
                let text = line.to_string();
                text_width(&text[..text.find("kind").unwrap()])
            })
            .collect();
        assert_eq!(starts, vec![starts[0]; 3]);
        assert_eq!(starts[0], "name  ".len() + 7 + "   ".len());
    }

    #[test]
    fn the_level_of_a_log_line_is_its_level_word_or_an_upper_case_level() {
        fn of(text: &str) -> Option<(&str, Role)> {
            level(text).map(|(start, end, role)| (&text[start..end], role))
        }
        assert_eq!(of("level=info ts=1 msg=x"), Some(("info", Role::Good)));
        assert_eq!(of("ts=1 level=warn msg=x"), Some(("warn", Role::Warning)));
        assert_eq!(of("ts=1 level=warning"), Some(("warning", Role::Warning)));
        assert_eq!(of("2026 ERROR disk full"), Some(("ERROR", Role::Bad)));
        assert_eq!(of("WARN low"), Some(("WARN", Role::Warning)));
        assert_eq!(of("INFO up"), Some(("INFO", Role::Good)));
        assert_eq!(of("an error in words"), None);
        assert_eq!(of("level=debug msg=x"), None);
        assert_eq!(of(""), None);
    }

    #[test]
    fn a_log_line_is_a_dim_time_then_the_text_with_the_level_word_in_its_role() {
        let theme = Theme::new(Depth::Ansi16);
        let line = super::log_line("13:42:03", None, "level=error msg=x", 80, theme);
        let styled: Vec<(&str, Style)> = line
            .spans
            .iter()
            .map(|span| (span.content.as_ref(), span.style))
            .collect();
        assert_eq!(
            styled,
            [
                ("13:42:03  ", theme.dim()),
                ("level=", Style::new()),
                ("error", theme.bad()),
                (" msg=x", Style::new()),
            ]
        );
        let plain = super::log_line("13:42:03", None, "no level", 80, theme);
        assert_eq!(plain.spans[1].style, Style::new());
    }

    #[test]
    fn the_tab_line_keeps_the_open_title_and_marks_hidden_ones() {
        let lab = lab_devices_model();
        let five = lab.device_tabs();
        let lab_lines: Vec<String> = five.iter().map(|tab| tab_text(five, *tab)).collect();
        assert_eq!(
            lab_lines,
            [
                " Overview   Ifaces  Config ›",
                "Overview   Ifaces   Config ›",
                "Overview  Ifaces   Config  ›",
                "‹ Ifaces  Config   Timeline  ›",
                "‹ Config  Timeline   Logs  ›",
                "‹ Timeline  Logs   Terminal ",
            ]
        );

        let environment_lines: Vec<String> = DEVICE_TABS
            .iter()
            .map(|tab| tab_text(&DEVICE_TABS, *tab))
            .collect();
        assert_eq!(
            environment_lines,
            [
                " Overview   Ifaces  Timeline  Logs",
                "Overview   Ifaces   Timeline  Logs",
                "Overview  Ifaces   Timeline   Logs",
                "Overview  Ifaces  Timeline   Logs ",
            ]
        );
    }

    const REFUSAL: &str = "nobs: lab deploy: node containers already exist (clab-nobs-t-book-nobs-t-srl1, clab-nobs-t-book-nobs-t-srl2); run nobs lab destroy first";
    const LAB_DIR: &str = "/home/me/My Labs/network observability/book lab/second edition/chapter files/copy for screen";
    const LONG_ERROR: &str = "cannot reach the Docker daemon at unix:///var/run/docker.sock while it asks for the newest lines of loki";
    const SIZES: [(u16, u16); 3] = [(60, 15), (80, 24), (100, 30)];

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Keys {
        Hints,
        Filter,
        Question,
    }

    struct Bench {
        build: fn() -> Model,
        selected: &'static str,
        run: char,
        question: char,
        filter: Option<&'static str>,
        detail: &'static str,
        tabs: &'static [(Tab, &'static str)],
        other: Option<(&'static str, &'static str, bool)>,
        fill: fn(&mut Model),
    }

    struct Walked {
        label: String,
        selected: &'static str,
        shown: Vec<(&'static str, &'static str, bool)>,
        buffer: Buffer,
        model: Model,
        width: u16,
        height: u16,
        rows: Vec<String>,
    }

    fn press(model: &mut Model, key: char) {
        handle(model, KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
    }

    fn devices_bench() -> Model {
        let mut lab = environment_located("infrahub");
        lab.dir = PathBuf::from(LAB_DIR);
        let mut model = devices_model(lab);
        model.apply(Update::Metrics(Ok(peer_samples(1.0))));
        model.apply(Update::DeviceLogs(
            "srl1".to_string(),
            Ok(vec![nobs_core::loki::Line {
                nanoseconds: 0,
                text: "link flap".to_string(),
            }]),
        ));
        model
    }

    fn services_bench() -> Model {
        let stacks = (1..=12)
            .map(|index| Stack {
                path: PathBuf::from(LAB_DIR),
                ..stack(
                    &format!("stack-{index:02}"),
                    &[("SONDA_SERVER_URL", "http://localhost:8085")],
                )
            })
            .collect();
        let mut model = opened_among(stacks);
        model.apply(listing(0, Ok(vec![row("sonda-server", "running")])));
        sonda_rows(&mut model);
        model
    }

    fn services_logs(model: &mut Model) {
        let lines = vec!["2026-11-09T13:53:32Z ready to serve".to_string()];
        model.apply(Update::Logs(0, "sonda-server".to_string(), Ok(lines)));
    }

    fn open_tab(model: &mut Model, tab: Tab) {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        if model.tab() == tab {
            return;
        }
        let services = model.workbench() == Workbench::Services;
        if services && model.services().is_empty() && tab == Tab::Sonda {
            model.apply(every_service_up(model.selected_stack()));
        }
        for _ in 0..model.services().len() {
            if !services || model.service_tabs().contains(&tab) {
                break;
            }
            press(model, 'j');
        }
        assert!(
            !services || model.service_tabs().contains(&tab),
            "no {tab:?} tab"
        );
        if services {
            handle(model, key(KeyCode::Enter));
        }
        while model.tab() != tab {
            handle(model, key(KeyCode::Tab));
        }
        if services {
            press(model, 'o');
            press(model, 'o');
        }
    }

    fn lab_bench(count: usize) -> Model {
        let dir = fixture("book-lab");
        let located = locate(&dir, Some(&dir)).unwrap();
        let first = stacks(Some(&located), Vec::new()).unwrap().remove(0);
        let chapters = (1..=count)
            .map(|index| Stack {
                name: format!("ch{index}"),
                path: PathBuf::from(LAB_DIR),
                ..first.clone()
            })
            .collect();
        let mut model = Model::new(Start {
            nodes: located.nodes(),
            topology: Some(located.topology()),
            lab: Some(Located {
                dir: PathBuf::from(LAB_DIR),
                ..located
            }),
            home: Workbench::Lab,
            chooser: false,
            ..start(chapters)
        });
        for _ in 1..count {
            press(&mut model, 'j');
        }
        model.apply(Update::Nodes(Ok(vec![NodeRow {
            name: "nobs-t-srl1".to_string(),
            kind: "nokia_srlinux".to_string(),
            state: Some("running".to_string()),
        }])));
        model
    }

    #[test]
    fn no_row_of_any_help_is_cut_at_60_columns() {
        let area = Rect::new(0, 0, 60, 15);
        let builds: [fn() -> Model; 3] = [|| lab_bench(2), devices_bench, services_bench];
        let mut cut = Vec::new();
        for build in builds {
            for key in ['1', '2', '3', '4'] {
                let mut model = build();
                press(&mut model, key);
                press(&mut model, '?');
                let (_, [_, _, _, body, bottom, _]) = regions(&model, area);
                let layout = help_layout(&model, body.union(bottom));
                let (first, second) = layout.entries.split_at(usize::from(layout.rows));
                let middle = layout.inner.width / 2;
                for (entries, width) in [(first, middle), (second, layout.inner.width - middle)] {
                    for line in help_column(entries, model.theme()) {
                        if line.width() > usize::from(width) {
                            cut.push(format!("{:?} {width}: {line}", model.workbench()));
                        }
                    }
                }
            }
        }

        assert!(cut.is_empty(), "{cut:#?}");
    }

    #[test]
    fn q_asks_if_busy_in_every_help_of_a_lab_with_nodes_and_asks_in_a_run_elsewhere() {
        let builds: [fn() -> Model; 3] = [|| lab_bench(2), devices_bench, services_bench];
        let mut seen = Vec::new();
        for build in builds {
            for key in ['1', '2', '3', '4'] {
                let mut model = build();
                press(&mut model, key);
                let quit = help_entries(&model)
                    .into_iter()
                    .find(|(key, _)| key == "q")
                    .map(|(_, meaning)| meaning);
                seen.push((model.lab_with_nodes(), model.workbench(), quit));
            }
        }

        let wanted: Vec<_> = seen
            .iter()
            .map(|&(nodes, workbench, _)| {
                let words = if nodes {
                    "quit; asks if busy"
                } else {
                    "quit; asks in a run"
                };
                (nodes, workbench, Some(words))
            })
            .collect();
        assert_eq!(seen, wanted);
        let mut with_nodes: Vec<String> = seen
            .iter()
            .filter(|seen| seen.0)
            .map(|seen| format!("{:?}", seen.1))
            .collect();
        with_nodes.sort();
        with_nodes.dedup();
        assert_eq!(with_nodes, ["Devices", "Lab", "Observability", "Services"]);
        assert!(seen.iter().any(|seen| !seen.0));
    }

    fn benches() -> [Bench; 4] {
        let lab = |build: fn() -> Model, selected, detail| Bench {
            build,
            selected,
            run: 'X',
            question: 'U',
            filter: None,
            detail,
            tabs: &[(Tab::Overview, "topology")],
            other: Some((" nodes ", "nobs-t-s", false)),
            fill: |_| {},
        };
        [
            Bench {
                build: devices_bench,
                selected: "▌   srl1",
                run: 'm',
                question: 'm',
                filter: Some("srl"),
                detail: " srl1 ",
                tabs: &[
                    (Tab::Overview, "kind "),
                    (Tab::Interfaces, "ethernet-1/1"),
                    (Tab::Timeline, "link flap"),
                    (Tab::Logs, "link flap"),
                ],
                other: Some((" devices ", "BgpSessio", true)),
                fill: |_| {},
            },
            Bench {
                build: services_bench,
                selected: "▌ ● sonda",
                run: 'u',
                question: 'p',
                filter: None,
                detail: " sonda-server ",
                tabs: &[
                    (Tab::Overview, "image"),
                    (Tab::Logs, "ready to serve"),
                    (Tab::Sonda, "cpu"),
                ],
                other: None,
                fill: services_logs,
            },
            lab(|| lab_bench(2), "▌ ch2", " ch2 "),
            lab(|| lab_bench(10), "▌ ch10", " ch10 "),
        ]
    }

    fn staged(bench: &Bench, tab: Tab, error: bool, keys: Keys, pane: bool) -> Model {
        let mut model = (bench.build)();
        open_tab(&mut model, tab);
        (bench.fill)(&mut model);
        press(&mut model, bench.run);
        press(&mut model, 'y');
        for line in ["pulling", "created", REFUSAL] {
            model.apply(Update::ActionLine(line.to_string()));
        }
        model.apply(Update::ActionEnded(End::Exited(0)));
        if !pane {
            handle(&mut model, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        }
        if error {
            model.apply(Update::Logs(
                0,
                "loki".to_string(),
                Err(LONG_ERROR.to_string()),
            ));
        }
        match (keys, bench.filter) {
            (Keys::Hints, _) => {}
            (Keys::Filter, Some(filter)) => {
                press(&mut model, '/');
                filter.chars().for_each(|typed| press(&mut model, typed));
            }
            (Keys::Filter, None) => unreachable!(),
            (Keys::Question, _) => press(&mut model, bench.question),
        }
        model
    }

    fn drawn(model: &mut Model, width: u16, height: u16) -> Vec<String> {
        rows_of(&drawn_buffer(model, width, height))
    }

    fn drawn_buffer(model: &mut Model, width: u16, height: u16) -> Buffer {
        model.tick(model.now(), UNIX_EPOCH, (width, height));
        painted_on(width, height, |frame| draw(frame, model))
    }

    fn painted(width: u16, height: u16, paint: impl FnOnce(&mut Frame)) -> Vec<String> {
        rows_of(&painted_on(width, height, paint))
    }

    pub(crate) fn painted_on(width: u16, height: u16, paint: impl FnOnce(&mut Frame)) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(paint).unwrap();
        terminal.backend().buffer().clone()
    }

    fn rows_of(buffer: &Buffer) -> Vec<String> {
        let area = buffer.area;
        (0..area.height)
            .map(|y| {
                let row: String = (0..area.width).map(|x| buffer[(x, y)].symbol()).collect();
                row.trim_end().to_string()
            })
            .collect()
    }

    fn walk() -> Vec<Walked> {
        let mut walked = Vec::new();
        for bench in benches() {
            for &(tab, row) in bench.tabs {
                for (width, height) in SIZES {
                    for error in [false, true] {
                        for keys in [Keys::Hints, Keys::Filter, Keys::Question] {
                            if keys == Keys::Filter && bench.filter.is_none() {
                                continue;
                            }
                            for pane in [false, true] {
                                let mut model = staged(&bench, tab, error, keys, pane);
                                let buffer = drawn_buffer(&mut model, width, height);
                                let rows = rows_of(&buffer);
                                walked.push(Walked {
                                    label: format!(
                                        "{} {tab:?} {width}x{height} error {error} {keys:?} pane {pane}",
                                        bench.selected
                                    ),
                                    selected: bench.selected,
                                    shown: [(bench.detail, row, false)].into_iter().chain(bench.other).collect(),
                                    buffer,
                                    model,
                                    width,
                                    height,
                                    rows,
                                });
                            }
                        }
                    }
                }
            }
        }
        walked
    }

    fn boxed(buffer: &Buffer, title: &str, focused: bool) -> Vec<String> {
        let corners = focused_cells(buffer, "╭");
        let grid: Vec<Vec<char>> = rows_of(buffer)
            .iter()
            .map(|row| row.chars().collect())
            .collect();
        let top: Vec<char> = format!("╭{title}").chars().collect();
        for (y, row) in grid.iter().enumerate() {
            let Some(left) = row.windows(top.len()).position(|seen| seen == top) else {
                continue;
            };
            let at = (u16::try_from(left).unwrap(), u16::try_from(y).unwrap());
            if corners.contains(&at) != focused {
                continue;
            }
            let right = row[left..]
                .iter()
                .position(|cell| *cell == '╮')
                .map_or(row.len(), |at| left + at);
            return grid[y + 1..]
                .iter()
                .take_while(|row| row.get(left).copied() != Some('╰'))
                .map(|row| {
                    let end = right.min(row.len());
                    row.get(left + 1..end).unwrap_or_default().iter().collect()
                })
                .collect();
        }
        Vec::new()
    }

    fn pane_inside(rows: &[String]) -> Option<Vec<String>> {
        let top = rows.iter().position(|row| row.starts_with("╭ run"))?;
        let inside = rows[top + 1..]
            .iter()
            .take_while(|row| !row.starts_with('╰'))
            .map(|row| {
                let row = row.strip_prefix('│').unwrap_or(row);
                row.strip_suffix('│').unwrap_or(row).trim_end().to_string()
            })
            .collect();
        Some(inside)
    }

    fn cut_at_a_word(shown: &str, full: &str, keep: Keep) -> bool {
        shown == full
            || match keep {
                Keep::Start => shown
                    .strip_suffix(" …")
                    .is_some_and(|kept| full.starts_with(&format!("{kept} "))),
                Keep::End => shown
                    .strip_prefix("… ")
                    .is_some_and(|kept| full.ends_with(&format!(" {kept}"))),
            }
    }

    #[test]
    fn the_walk_runs_a_three_row_command_and_a_three_row_last_line_at_60_columns() {
        for bench in benches() {
            let model = staged(&bench, bench.tabs[0].0, false, Keys::Hints, true);
            let run = model.run().unwrap();

            assert_eq!(command_rows(run, 58).len(), 3, "{}", bench.selected);
            assert_eq!(wrapped(REFUSAL, 58).len(), 3, "{}", bench.selected);
        }
    }

    #[test]
    fn every_frame_of_the_walk_shows_the_selected_row_a_row_of_every_other_list_and_the_key_line() {
        for walked in walk() {
            let Walked {
                label,
                selected,
                shown,
                mut buffer,
                mut model,
                width,
                height,
                mut rows,
            } = walked;
            let screen = rows.join("\n");
            let keys: Vec<String> = key_line(&model, usize::from(width))
                .iter()
                .map(|row| row.trim_end().to_string())
                .collect();

            assert_eq!(
                rows[rows.len() - keys.len()..],
                keys[..],
                "{label}\n{screen}"
            );
            if model.question().is_some() {
                code(&mut model, KeyCode::Esc);
                model.clear_notice();
                buffer = drawn_buffer(&mut model, width, height);
                rows = rows_of(&buffer);
            }
            let screen = rows.join("\n");
            let narrow = selected.replacen("▌ ", "▌", 1);
            assert!(
                rows.iter()
                    .any(|row| row.contains(selected) || row.contains(&narrow)),
                "{label}\n{screen}"
            );
            for (title, row, focused) in shown {
                let inside = boxed(&buffer, title, focused);
                assert!(
                    inside.iter().any(|line| line.contains(row)),
                    "{label}: {row} in{title}\n{screen}"
                );
            }
        }
    }

    #[test]
    fn the_first_shown_row_carries_the_mark_after_the_filter_hides_the_cursor_row() {
        let cases = [(devices_bench(), "2", " devices ", "srl2")];
        for (mut model, filter, list, name) in cases {
            press(&mut model, '/');
            filter.chars().for_each(|typed| press(&mut model, typed));

            let buffer = drawn_buffer(&mut model, 60, 15);

            let screen = rows_of(&buffer).join("\n");
            let marked: Vec<String> = boxed(&buffer, list, true)
                .into_iter()
                .filter(|row| row.starts_with('▌'))
                .collect();
            assert_eq!(marked.len(), 1, "{screen}");
            assert!(marked[0].contains(name), "{screen}");
            assert!(
                !boxed(&buffer, &format!(" {name} "), false).is_empty(),
                "{screen}"
            );
        }
    }

    #[test]
    fn a_row_of_several_facts_shows_the_facts_that_fit_whole_then_an_ellipsis_at_60_columns() {
        let mut wide = Vec::new();
        let mut narrow = Vec::new();
        for tab in [Tab::Overview, Tab::Timeline] {
            let mut model = devices_bench();
            open_tab(&mut model, tab);
            wide.extend(boxed(&drawn_buffer(&mut model, 100, 30), " srl1 ", false));
            narrow.extend(boxed(&drawn_buffer(&mut model, 60, 15), " srl1 ", false));
        }
        let mut cut = 0;
        for start in ["kind ", "maintenance ", "BGP sessions   ", "last "] {
            let find = |rows: &[String]| {
                let row = rows
                    .iter()
                    .find(|row| row.starts_with(&format!(" {start}")))
                    .unwrap_or_else(|| panic!("{start}\n{}", rows.join("\n")));
                row.trim_end().to_string()
            };
            let (whole, shown) = (find(&wide), find(&narrow));
            if shown == whole {
                continue;
            }
            cut += 1;
            let kept = shown.strip_suffix(" …").unwrap_or(&shown);
            assert!(
                whole.starts_with(&format!("{kept}  ")),
                "{shown:?} is not whole facts of {whole:?}"
            );
        }
        assert!(cut > 0);
    }

    #[test]
    fn a_firing_alert_and_a_session_not_up_stand_above_the_graphs_at_60_columns() {
        let mut model = devices_bench();
        let mut samples = peer_samples(1.0);
        samples[1].value = 3.0;
        model.apply(Update::Metrics(Ok(samples)));
        model.apply(Update::Alerts(Ok(vec![alert(
            "srl1",
            "a00",
            "2026-11-09T13:59:00Z",
        )])));
        open_tab(&mut model, Tab::Overview);

        let rows = boxed(&drawn_buffer(&mut model, 60, 15), " srl1 ", false);

        let screen = rows.join("\n");
        assert!(rows.iter().any(|row| row.contains("a00")), "{screen}");
        assert!(
            rows.iter()
                .any(|row| row.contains("10.1.7.2") && row.contains("idle")),
            "{screen}"
        );
    }

    #[test]
    fn two_alerts_of_one_name_on_one_device_show_their_interface_or_peer() {
        let labelled = |key: &str, value: &str| {
            let mut alert = alert("srl1", "a00", "2026-11-09T13:59:00Z");
            alert.labels.insert(key.to_string(), value.to_string());
            alert
        };
        let names = names::Names::default();
        let alerts = vec![
            labelled(&names.interface, "ethernet-1/1"),
            labelled(&names.bgp.peer, "10.1.7.2"),
        ];
        let mut model = devices_bench();
        model.apply(Update::Alerts(Ok(alerts.clone())));
        open_tab(&mut model, Tab::Overview);
        let screen = drawn(&mut model, 100, 30).join("\n");
        assert!(screen.contains("a00 ethernet-1/1"), "{screen}");

        let mut model = moved(devices_model(environment_located("infrahub")), '3', 1);
        model.apply(Update::Alerts(Ok(alerts)));
        let screen = drawn(&mut model, 100, 30).join("\n");
        assert!(screen.contains("a00 ethernet-1/1"), "{screen}");
        assert!(screen.contains("a00 10.1.7.2"), "{screen}");
    }

    #[test]
    fn with_every_session_up_and_no_alert_the_graphs_come_first() {
        let mut model = devices_bench();
        open_tab(&mut model, Tab::Overview);

        let rows = boxed(&drawn_buffer(&mut model, 100, 30), " srl1 ", false);

        let at = |start: &str| rows.iter().position(|row| row.starts_with(start));
        assert_eq!(at(" Graphs"), Some(6), "{}", rows.join("\n"));
        assert!(at(" Graphs") < at(" BGP sessions"), "{}", rows.join("\n"));
    }

    #[test]
    fn every_question_of_the_walk_shows_whole_with_y_n_in_one_row() {
        for Walked {
            label,
            model,
            buffer,
            ..
        } in walk()
        {
            let Some(question) = model.question() else {
                continue;
            };
            let rows = boxed(&buffer, " question ", true);
            let joined: Vec<&str> = rows.iter().map(|row| row.trim()).collect();

            let asked = [question.text()]
                .into_iter()
                .chain(question.command().map(str::to_string))
                .collect::<Vec<_>>()
                .join(" ");
            assert_eq!(joined.join(" "), asked.replace(NO_BREAK, " "), "{label}");
            assert!(rows.iter().any(|row| row.contains("y/n")), "{label}");
        }
    }

    #[test]
    fn the_run_pane_shows_the_whole_command_above_the_newest_output_or_only_the_newest_output() {
        for Walked {
            label,
            model,
            width,
            height,
            rows,
            ..
        } in walk()
        {
            let large = width >= 80 && height >= 24;
            let screen = rows.join("\n");
            let Some(inside) = pane_inside(&rows) else {
                assert!(!(large && model.run_pane()), "{label}\n{screen}");
                continue;
            };
            let run = model.run().unwrap();
            let inner = usize::from(width) - 2;
            let command = format!("$ nobs {}", run.command);
            let command_rows = wrapped(&command, inner).len();
            let last = wrapped(REFUSAL, inner).len();
            let both_fit = command_rows + last <= inside.len();
            let output: Vec<String> = run
                .lines
                .iter()
                .flat_map(|line| wrapped(line, inner))
                .collect();

            assert!(both_fit || !large, "{label}\n{screen}");
            if both_fit {
                assert_eq!(
                    inside[..command_rows].join(" "),
                    command.replace(NO_BREAK, " "),
                    "{label}\n{screen}"
                );
            } else {
                assert_eq!(
                    inside[..],
                    output[output.len() - inside.len()..],
                    "{label}\n{screen}"
                );
            }
        }
    }

    #[test]
    fn a_flag_and_its_value_share_a_row_at_every_width_where_they_fit() {
        let lab_dir = format!("--environment {}", fixture("book-lab").display());
        let bench_dir = format!("--environment {LAB_DIR}");
        let cases = [
            ('D', vec![bench_dir.as_str(), "-s ch1"]),
            ('m', vec![bench_dir.as_str(), "-d srl1"]),
            ('P', vec![lab_dir.as_str()]),
        ];
        for (key, pairs) in cases {
            for width in 60..=100 {
                let mut model = match key {
                    'm' => devices_bench(),
                    'P' => book_model(),
                    _ => lab_bench(1),
                };
                press(&mut model, key);
                let columns = u16::try_from(width).unwrap();
                let question = boxed(&drawn_buffer(&mut model, columns, 30), " question ", true);
                let question_room = (width - 4).min(80) - 3;
                press(&mut model, 'y');
                let run = model.run().unwrap();
                let short = |pair: &&str| match pair.strip_prefix("--environment ") {
                    Some(dir) => format!(
                        "--environment {}",
                        Path::new(dir).file_name().unwrap().to_string_lossy()
                    ),
                    None => pair.to_string(),
                };
                let asked: Vec<String> = pairs.iter().map(short).collect();
                let ran: Vec<String> = pairs.iter().map(|pair| pair.to_string()).collect();
                for (rows, room, pairs) in [
                    (question, question_room, asked),
                    (command_rows(run, width - 2), width - 2, ran),
                ] {
                    for pair in &pairs {
                        let whole_word = |word: &str| {
                            word.chars().count() > room
                                || rows
                                    .iter()
                                    .any(|row| row.split(' ').any(|seen| seen == word))
                        };
                        let kept = if pair.chars().count() <= room {
                            rows.iter().any(|row| row.contains(pair))
                        } else {
                            pair.split(' ').all(whole_word)
                        };
                        assert!(kept, "{key} {width} {pair}\n{}", rows.join("\n"));
                    }
                }
                for room in 0..run.words.chars().count() {
                    let cut = cut_words(&run.words, room, Keep::Start);
                    assert!(
                        !cut.ends_with("-s …") && !cut.ends_with("-d …"),
                        "{key} {room} {cut}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_run_title_the_error_row_and_the_last_row_end_at_a_whole_word() {
        for Walked {
            label, model, rows, ..
        } in walk()
        {
            let screen = rows.join("\n");
            let words = &model.run().unwrap().words.replace(NO_BREAK, " ");
            let shown_after = |anchor: &str| {
                rows.iter()
                    .filter(|row| anchor.contains(LAST_RUN) || !row.contains(LAST_RUN))
                    .find_map(|row| row.split_once(anchor))
                    .and_then(|(_, rest)| rest.split("  ").next())
            };
            if let Some(title) = shown_after("run  ") {
                assert!(
                    cut_at_a_word(title, words, Keep::Start),
                    "{label}\n{screen}"
                );
            }
            if let Some(last) = shown_after("│ Last run   ") {
                assert!(cut_at_a_word(last, words, Keep::Start), "{label}\n{screen}");
            }
            if let Some((source, text, _)) = model.error() {
                let (shown, age) = rows[2].rsplit_once("  ").unwrap();
                let seconds = age.strip_suffix("s ago").unwrap_or(age);
                assert!(seconds.parse::<u64>().is_ok(), "{label}\n{screen}");
                let shown = shown.strip_prefix(&format!(" {source}: ")).unwrap();
                assert!(cut_at_a_word(shown, text, Keep::End), "{label}\n{screen}");
            }
        }
    }

    #[test]
    fn a_long_error_keeps_its_source_its_reason_and_its_age() {
        let mut model = Model::new(start(vec![stack("a", &[])]));
        model.apply(every_service_up(0));
        model.apply(Update::Metrics(Err(
            "cannot reach http://localhost:9090: io: Connection refused (os error 61)".to_string(),
        )));

        let rows = drawn(&mut model, 60, 15);

        assert_eq!(
            rows[2],
            " metrics: … io: Connection refused (os error 61)  0s ago",
            "{}",
            rows.join("\n")
        );
    }

    #[test]
    fn a_long_error_of_a_stack_with_a_wide_name_keeps_its_whole_age() {
        let mut model = Model::new(start(vec![stack("日本日本日本", &[])]));
        model.apply(Update::Services(
            0,
            names(1),
            Err(
                "cannot reach http://localhost:9090: io: Connection refused (os error 61)"
                    .to_string(),
            ),
        ));

        let rows = drawn(&mut model, 60, 15);

        assert_eq!(
            rows[2],
            " ps 日 本 日 本 日 本 : … Connection refused (os error 61)  0s ago"
        );
    }

    #[test]
    fn a_wide_state_word_is_whole_in_the_nodes_box_and_in_a_marked_column() {
        let mut model = lab_bench(1);
        model.apply(Update::Nodes(Ok(vec![NodeRow {
            name: "srl1".to_string(),
            kind: "srl".to_string(),
            state: Some("日本日本".to_string()),
        }])));

        let rows = drawn(&mut model, 100, 30);

        let shown = rows
            .iter()
            .filter_map(|row| row.split("││").next())
            .any(|row| row.contains("○ 日 本 日 本"));
        assert!(shown, "{}", rows.join("\n"));
        assert_eq!(marked_width(&[["日本"]], 0), 4 + MARK_WIDTH);
    }

    #[test]
    fn the_switcher_row_ends_with_its_keys_and_quit_hint_at_every_width() {
        for Walked { label, rows, .. } in walk() {
            assert!(rows[1].ends_with("? help  q quit"), "{label}\n{}", rows[1]);
        }
    }

    #[test]
    fn the_header_holds_no_service_count() {
        let mut headers = Vec::new();
        for count in [0, 1, 2] {
            let mut model = opened("a");
            model.apply(Update::Services(0, names(count), Ok(Vec::new())));
            for (width, height) in SIZES {
                let screen = drawn(&mut model, width, height);

                headers.push((width, screen[0].clone()));
            }
        }
        for (width, header) in &headers {
            let first = headers.iter().find(|(other, _)| other == width).unwrap();
            assert_eq!(header, &first.1, "{width}");
        }
    }

    fn names(count: usize) -> Result<Vec<String>, String> {
        Ok((1..=count).map(|index| format!("s{index:02}")).collect())
    }

    fn opened(name: &str) -> Model {
        opened_among(vec![stack(name, &[])])
    }

    fn row_with<'a>(screen: &'a [String], text: &str) -> &'a str {
        screen
            .iter()
            .find(|row| row.contains(text))
            .unwrap_or_else(|| panic!("no row with {text}\n{}", screen.join("\n")))
    }

    #[test]
    fn a_chapter_with_no_container_whose_file_defines_one_service_reads_0_of_1_running() {
        let mut model = lab_bench(1);
        model.apply(Update::Services(0, defined(&["sleeper"]), Ok(Vec::new())));

        for (width, height) in [(60, 15), (100, 30)] {
            let rows = drawn(&mut model, width, height);
            let screen = rows.join("\n");

            assert!(screen.contains(" Services   0 of 1 running"), "{screen}");
            assert!(
                row_with(&rows, "▌ ch1 ").contains(" ● down 0/1"),
                "{screen}"
            );
        }
    }

    #[test]
    fn a_compose_that_cannot_answer_shows_a_question_mark_names_config_and_clears_when_it_answers()
    {
        let mut model = lab_bench(1);
        let listed = || Ok(vec![row("sleeper", "running")]);

        model.apply(Update::Services(
            0,
            Err("no such file".to_string()),
            listed(),
        ));
        let screen = drawn(&mut model, 100, 30).join("\n");

        assert_eq!(model.stack_state(0).text(), "?");
        assert_eq!(model.stack_state(0).total(), None);
        assert!(screen.contains(" Services   ?"), "{screen}");
        let (source, text, _) = model.error().unwrap();
        assert_eq!((source, text), ("config ch1", "no such file"));

        model.apply(Update::Services(0, defined(&["sleeper"]), listed()));
        let screen = drawn(&mut model, 100, 30).join("\n");

        assert_eq!(model.stack_state(0).text(), "up 1/1");
        assert!(screen.contains(" Services   1 of 1 running"), "{screen}");
        assert_eq!(model.error(), None);
    }

    #[test]
    fn every_place_reads_the_one_pair() {
        let mut model = opened("packt");
        model.apply(Update::Services(0, names(22), Ok(Vec::new())));
        press(&mut model, 'e');
        assert!(row_with(&drawn(&mut model, 100, 30), "│▌ packt").contains("● down 0/22"));

        let three = vec![row("a", "running"), row("b", "running"), row("c", "exited")];
        model.apply(Update::Services(
            0,
            Err("cannot read".to_string()),
            Ok(three),
        ));
        let screen = drawn(&mut model, 100, 30);

        assert!(row_with(&screen, "│▌ packt").contains("○ ?"));
    }

    #[test]
    fn a_stack_state_takes_its_mark_from_the_word_it_shows() {
        let theme = theme();
        for (stack, mark, role) in [
            (
                StackState::Up {
                    running: 7,
                    total: 7,
                },
                Mark::Dot,
                Role::Good,
            ),
            (
                StackState::Up {
                    running: 2,
                    total: 3,
                },
                Mark::Dot,
                Role::Warning,
            ),
            (StackState::Down { total: 2 }, Mark::Dot, Role::Bad),
            (StackState::Unknown, Mark::Hollow, Role::Dim),
            (StackState::Failed, Mark::Hollow, Role::Dim),
        ] {
            let style = theme.role(role);
            assert_eq!(
                stack_marked(&stack, theme),
                [
                    Span::styled(format!("{} ", theme.glyph(mark)), style),
                    Span::styled(stack.text(), style)
                ],
                "{stack:?}"
            );
        }
    }

    #[test]
    fn a_long_stack_name_gives_way_so_the_state_stays_whole_at_60_columns() {
        let mut model = opened("nobs-t-packt");
        model.apply(Update::Services(0, names(22), Ok(Vec::new())));
        press(&mut model, 'e');
        let screen = drawn(&mut model, 60, 15);

        let row = row_with(&screen, "│▌nobs");
        assert!(
            row.contains(" ● down 0/22 ") && row.ends_with("›│"),
            "{row}"
        );
    }

    #[test]
    fn a_long_path_gives_way_so_the_chooser_state_stays_whole_at_60_columns() {
        let packt = Stack {
            path: PathBuf::from(LAB_DIR),
            ..stack("packt", &[])
        };
        let mut model = Model::new(start(vec![packt]));
        model.apply(Update::Services(0, names(13), Ok(Vec::new())));
        let screen = drawn(&mut model, 60, 15);

        assert!(row_with(&screen, "│▌packt").contains("…y for screen ● down 0/13"));
    }

    #[test]
    fn two_long_folders_with_the_same_start_keep_their_ends_in_the_chooser() {
        let long = |name: &str| Stack {
            path: PathBuf::from(
                "/Users/nobs-t/projects/nobs/target/workshop-run/workshops/workshops",
            )
            .join(name),
            ..stack(name, &[])
        };
        let address = format!("http://nobs-t-sonda:8080/{}end", "long/".repeat(12));
        let sonda = Stack {
            kind: StackKind::Sonda,
            ..stack("sonda only", &[("SONDA_SERVER_URL", &address)])
        };
        let mut model = Model::new(start(vec![long("packt"), long("autocon5"), sonda]));
        for index in [0, 1] {
            model.apply(Update::Services(index, names(13), Ok(Vec::new())));
        }
        for (width, height) in SIZES {
            let screen = drawn(&mut model, width, height);
            let shown = screen.join("\n");
            let place = |name: &str| {
                let row = row_with(&screen, name);
                let (_, rest) = row.split_once(" environment ").unwrap();
                let (place, state) = rest.split_once('●').unwrap();
                assert!(state.starts_with(" down 0/13 "), "{shown}");
                place.trim().to_string()
            };
            let (packt, autocon5) = (place("packt "), place("autocon5 "));

            assert_ne!(packt, autocon5, "{shown}");
            for (place, end) in [(packt, "/packt"), (autocon5, "/autocon5")] {
                assert!(place.starts_with("/Users/"), "{shown}");
                assert!(place.contains('…') && place.ends_with(end), "{shown}");
            }
            let sonda = row_with(&screen, " sonda only ");
            let cut = sonda[sonda.find("http://").unwrap()..].split(' ').next();
            assert!(cut.unwrap().ends_with('…'), "{shown}");
        }
    }

    #[test]
    fn a_refused_row_keeps_its_mark_and_does_not_open() {
        let long = "old-lab-that-nobody-renamed-after-the-workshop";
        for (name, (width, height)) in ["old-lab", "old-lab-with-a-long-name", long]
            .into_iter()
            .flat_map(|name| SIZES.map(|size| (name, size)))
        {
            for pressed in [KeyCode::Enter, KeyCode::Right, KeyCode::Char('l')] {
                let mut model = Model::new(start(vec![stack("packt", &[]), refused_stack(name)]));
                press(&mut model, 'j');
                let screen = drawn(&mut model, width, height);
                let shown = screen.join("\n");

                let row = row_with(&screen, "refused").trim_end_matches(['│', ' ']);
                assert!(row.ends_with(" ● refused"), "{shown}");
                assert!(row_with(&screen, " packt ").ends_with("›│"), "{shown}");
                let (_, rest) = row.split_once(" environment ").unwrap();
                match rest.trim_end_matches("● refused").trim() {
                    "" => assert_eq!((name, width), (long, 60), "{shown}"),
                    whole if whole == REASON => {}
                    cut => {
                        let kept = cut.strip_suffix('…').expect(&shown);
                        assert!(REASON.starts_with(kept), "{shown}");
                    }
                }

                assert_eq!(code(&mut model, pressed), [], "{pressed:?}");

                assert!(model.chooser(), "{pressed:?}");
                assert_eq!(model.selected_stack(), 1);
                let screen = drawn(&mut model, width, height);
                let keys = key_line(&model, usize::from(width)).len();
                assert_eq!(
                    screen[screen.len() - keys..].concat().replace(' ', ""),
                    format!("{name} not opened: /ws/{name}/nobs.toml: {REASON}").replace(' ', ""),
                );
                assert!(screen.iter().any(|row| row.contains("● refused")));
            }
        }
    }

    #[test]
    fn the_chooser_shows_the_running_action() {
        for (width, height) in [(60, 15), (80, 24), (100, 30)] {
            let above_the_keys = |model: &mut Model| {
                let screen = drawn(model, width, height);
                screen[screen.len() - 2].trim_end().to_string()
            };
            let mut model = opened_among(vec![stack("one", &[]), stack("packt", &[])]);
            press(&mut model, 'e');
            let before = above_the_keys(&mut model);
            assert!(!before.contains(" run "), "{before}");
            code(&mut model, KeyCode::Esc);

            press(&mut model, 'u');
            for folded in [false, true] {
                if folded {
                    code(&mut model, KeyCode::Esc);
                }
                assert_eq!(model.run_pane(), !folded);
                press(&mut model, 'e');
                assert_eq!(above_the_keys(&mut model), " run  one up  running 0s");
                code(&mut model, KeyCode::Esc);
            }
        }
    }

    #[test]
    fn the_key_line_on_a_refused_row_says_enter_why() {
        for (width, height) in SIZES {
            for (reopened, back) in [(false, ""), (true, "Esc back  ")] {
                let rows = vec![stack("packt", &[]), refused_stack("old-lab")];
                let mut model = if reopened {
                    opened_among(rows)
                } else {
                    Model::new(start(rows))
                };
                if reopened {
                    press(&mut model, 'e');
                }
                assert_eq!(model.chooser_reopened(), reopened);
                for (pressed, word) in [('j', "why"), ('k', "open")] {
                    press(&mut model, pressed);
                    let screen = drawn(&mut model, width, height);
                    assert_eq!(
                        screen.last().unwrap().trim_end(),
                        format!(" Enter {word}  {back}j/k select  q quit  a actions  ? help"),
                        "{width}x{height}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_keys_box_on_a_refused_row_says_enter_why() {
        for (width, height) in SIZES {
            let rows = vec![stack("packt", &[]), refused_stack("old-lab")];
            let mut model = Model::new(start(rows));
            for (pressed, word) in [('j', "why"), ('k', "open")] {
                press(&mut model, pressed);
                press(&mut model, '?');
                let screen = drawn(&mut model, width, height);
                let row = row_with(&screen, "→ l Enter");
                assert!(row.contains(&format!("→ l Enter {word} ")), "{row}");
                press(&mut model, '?');
                let full = help_text(&model);
                assert!(full.contains(&"→ l Enter  open it".to_string()), "{full:?}");
                press(&mut model, '?');
                assert!(!model.help());
            }
        }
    }

    #[test]
    fn a_long_stack_name_never_cuts_the_count_in_the_title() {
        for length in 40..=70 {
            let mut model = opened(&"a".repeat(length));
            model.apply(Update::Services(0, names(22), Ok(Vec::new())));
            let screen = drawn(&mut model, 100, 30);
            let top = row_with(&screen, "╭ services");
            let title = &top[top.find("╮╭").unwrap()..];

            assert!(
                title.contains(" 22 services") || !title.contains('2'),
                "{title}"
            );
        }
    }

    #[test]
    fn a_closed_help_has_no_overflow_at_a_size_where_the_open_help_overflows() {
        let area = Rect::new(0, 0, 60, 15);
        let mut model = services_bench();

        assert_eq!(help_overflow(&model, area), 0);
        press(&mut model, '?');
        assert!(help_overflow(&model, area) > 0);
    }

    #[test]
    fn the_keys_box_marks_its_hidden_lines_on_its_bottom_border() {
        let mut model = services_bench();
        model.apply(Update::Logs(
            0,
            "loki".to_string(),
            Err(LONG_ERROR.to_string()),
        ));
        press(&mut model, '?');
        press(&mut model, '?');
        let bottom = |rows: &[String]| {
            rows.iter()
                .find(|row| row.trim_start().starts_with('╰'))
                .unwrap()
                .clone()
        };
        for mark in ["↓6", "↑1 ↓5", "↑2 ↓4"] {
            model.set_help_overflow(help_overflow(&model, Rect::new(0, 0, 60, 15)));
            let rows = drawn(&mut model, 60, 15);
            let screen = rows.join("\n");

            assert!(
                bottom(&rows).ends_with(&format!("─ {mark} ─╯")),
                "{mark}\n{screen}"
            );
            assert!(screen.contains(&keymap::MORE.text()), "{mark}\n{screen}");
            press(&mut model, 'j');
        }

        let rows = drawn(&mut model, 100, 30);

        assert!(
            bottom(&rows)
                .trim_start()
                .chars()
                .all(|c| "╰─╯".contains(c)),
            "{}",
            rows.join("\n")
        );
    }

    #[test]
    fn the_short_help_names_the_way_back_the_workbench_keys_and_the_actions_at_both_sizes() {
        for (width, height) in [(60, 15), (100, 30)] {
            let mut model = devices_bench();
            press(&mut model, 'l');
            press(&mut model, '?');
            let rows = drawn(&mut model, width, height);
            let screen = rows.join("\n");

            assert!(screen.contains("Esc back"), "{screen}");
            assert!(screen.contains("1 2 3 workbench"), "{screen}");
            assert!(
                screen.contains("a actions") || screen.contains("a all actions"),
                "{screen}"
            );
            assert!(screen.contains("╰"), "{screen}");
            assert_eq!(rows.len(), usize::from(height));
        }
    }

    #[test]
    fn an_open_menu_keeps_its_own_right_border_against_the_screen_border() {
        for (width, height) in [(60, 15), (100, 30)] {
            let mut model = devices_bench();
            press(&mut model, 'a');

            let rows = drawn(&mut model, width, height);

            let screen = rows.join("\n");
            let cells: Vec<Vec<char>> = rows.iter().map(|row| row.chars().collect()).collect();
            let top = rows
                .iter()
                .position(|row| row.contains("╭ actions"))
                .unwrap();
            let bottom = (top..rows.len())
                .find(|&at| cells[at][usize::from(width) - 2] == '╯')
                .expect(&screen);
            for row in &cells[top..=bottom] {
                let [menu, outer] = [row[row.len() - 2], row[row.len() - 1]];
                assert!("╮│╯█".contains(menu), "{screen}");
                assert!("╮│╯┤".contains(outer), "{screen}");
            }
        }
    }

    #[test]
    fn the_devices_list_has_full_headers_and_a_gap_of_two_when_the_screen_has_room() {
        let mut model = devices_bench();

        let wide = drawn(&mut model, 150, 40).join("\n");
        let narrow = drawn(&mut model, 100, 30).join("\n");

        assert!(wide.contains("KIND  HEALTH"), "{wide}");
        assert!(wide.contains("SYNC    ALERTS"), "{wide}");
        assert!(!wide.contains("HLTH") && !wide.contains("ALRT"), "{wide}");
        assert!(
            narrow.contains("HLTH") && narrow.contains("ALRT"),
            "{narrow}"
        );
        assert!(
            !narrow.contains("HEALTH") && !narrow.contains("ALERTS"),
            "{narrow}"
        );
    }

    #[test]
    fn an_open_menu_ends_above_the_bottom_border_of_its_pane() {
        for (width, height) in [(60, 15), (100, 30)] {
            let mut model = devices_bench();
            press(&mut model, 'a');

            let rows = drawn(&mut model, width, height);

            let screen = rows.join("\n");
            let cells: Vec<Vec<char>> = rows.iter().map(|row| row.chars().collect()).collect();
            let right = usize::from(width) - 1;
            let menu_bottom = cells
                .iter()
                .position(|row| row.get(right - 1) == Some(&'╯'))
                .expect(&screen);
            let pane_bottom = cells
                .iter()
                .position(|row| row.get(right) == Some(&'╯'))
                .expect(&screen);
            assert!(menu_bottom < pane_bottom, "{screen}");
            assert_eq!(cells[menu_bottom][right], '│', "{screen}");
        }
    }

    #[test]
    fn a_menu_taller_than_the_screen_scrolls_to_the_last_row_and_shows_the_scrollbar() {
        let mut model = devices_bench();
        press(&mut model, 'a');
        let rows = model.menu_rows();
        let last = model.menu_words(&rows[rows.len() - 1].0);
        for _ in 1..rows.len() {
            key(&mut model, KeyCode::Down);
        }

        let rows = drawn(&mut model, 60, 15);

        let screen = rows.join("\n");
        assert!(screen.contains(last.as_str()), "{screen}");
        let top = rows
            .iter()
            .position(|row| row.contains("╭ actions"))
            .expect(&screen);
        assert!(
            rows[top..]
                .iter()
                .any(|row| row.chars().nth_back(1) == Some('█')),
            "{screen}"
        );
    }

    #[test]
    fn the_menu_shows_its_title_and_its_selected_row_over_a_run_pane_that_fills_the_body() {
        for (width, height) in [(60, 15), (100, 30)] {
            let mut model = answered(&numbered(60));
            focus_run(&mut model, width, height);
            press(&mut model, 'a');
            let actions = model.menu_rows();
            assert!(actions.len() > 1, "{width}x{height}");
            for (at, (action, _)) in actions.iter().enumerate() {
                assert_eq!(model.menu(), Some(at), "{width}x{height}");

                let buffer = settled_buffer(&mut model, width, height);

                let area = Rect::new(0, 0, width, height);
                let (_, [_, _, _, body, _, _]) = regions(&model, area);
                assert_eq!(body.height, 0, "{width}x{height}");
                let rows = rows_of(&buffer);
                let screen = rows.join("\n");
                assert!(screen.contains("╭ actions"), "{screen}");
                let selected = selected_line(&buffer, area, model.theme().selected_row());
                let row = &rows[usize::from(selected.expect(&screen))];
                assert!(row.contains(&model.menu_words(action)), "{screen}");
                press(&mut model, 'j');
            }
        }
    }

    #[test]
    fn before_any_action_the_run_line_says_so_in_plain_words_and_offers_no_open() {
        let mut model = devices_bench();

        let rows = drawn(&mut model, 100, 30);

        let line = &rows[rows.len() - 2];
        assert_eq!(line.trim_end(), NOTHING_RAN, "{}", rows.join("\n"));
    }

    #[test]
    fn the_help_names_the_lab_switch_key_only_in_the_book_lab() {
        let mut book_services = lab_bench(2);
        press(&mut book_services, '2');
        for (model, switch) in [
            (devices_bench(), "1 2 3"),
            (services_bench(), "1 2 3"),
            (lab_bench(2), "1 2 3 4"),
            (book_services, "1 2 3 4"),
        ] {
            let entries = help_entries(&model);

            assert_eq!(
                entries[0],
                (switch.to_string(), "switch workbench"),
                "{:?}",
                model.workbench()
            );
        }
    }

    fn header_text(model: &Model, width: usize) -> String {
        let (left, right) = header_parts(model, width);
        format!("{left}|{right}")
    }

    #[test]
    fn the_header_of_the_devices_workbench_at_100_and_60_columns() {
        let mut model = devices_model(environment_located("infrahub"));
        let wide = drawn(&mut model, 100, 30);
        let narrow = drawn(&mut model, 60, 15);
        let clock = model.clock().to_string();

        assert_eq!(
            wide[0],
            format!(" nobs   environment nobs-t-one   1 devices   2 services   3 obs ▲1               m○? l● a● {clock}")
        );
        assert_eq!(
            narrow[0],
            " nobs   nobs-t-one   1 devices   2   3 ▲1         m○? l● a●"
        );
    }

    #[test]
    fn the_header_drops_obs_health_words_clock_label_tab_names_then_cuts_the_name() {
        let mut model = devices_model(environment_located("infrahub"));
        model.tick(model.now(), UNIX_EPOCH, (100, 30));
        let clock = model.clock().to_string();
        let kept: [&dyn Fn(&str) -> bool; 6] = [
            &|text| text.contains("observability"),
            &|text| text.contains("metrics"),
            &|text| text.contains(clock.as_str()),
            &|text| text.contains("environment"),
            &|text| text.contains("2 services"),
            &|text| !text.contains('…'),
        ];
        let lost: Vec<usize> = kept
            .iter()
            .map(|kept| {
                (20..=140)
                    .rev()
                    .find(|&width| !kept(&header_text(&model, width)))
                    .unwrap()
            })
            .collect();

        assert!(kept.iter().all(|kept| kept(&header_text(&model, 140))));
        assert!(lost.windows(2).all(|pair| pair[0] > pair[1]), "{lost:?}");
        for (kept, at) in kept.iter().zip(&lost) {
            assert!(
                (20..=*at).all(|width| !kept(&header_text(&model, width))),
                "{at}"
            );
        }
        for width in 60..=140 {
            let (left, right) = header_parts(&model, width);
            assert!(left.width() + 1 + right.width() < width, "{width}");
            let text = header_text(&model, width);
            assert!(
                text.contains("metrics ○ ?") || text.contains("m○?"),
                "{width} {text}"
            );
        }
    }

    #[test]
    fn the_open_workbench_is_filled_and_the_firing_count_stands_on_observability_in_bad() {
        let theme = Theme::new(Depth::Ansi16);
        let mut model = devices_model(environment_located("infrahub"));
        model.set_theme(theme);
        let (left, _) = header_parts(&model, 140);
        let spans: Vec<(String, Style)> = left
            .spans
            .iter()
            .map(|span| (span.content.to_string(), span.style))
            .collect();

        assert!(spans.contains(&(" 1 devices".to_string(), theme.open_workbench())));
        assert!(spans.contains(&(" 2 services".to_string(), theme.block())));
        assert!(spans.contains(&(" 3 observability".to_string(), theme.block())));
        assert!(spans.contains(&(" ▲1".to_string(), theme.block().patch(theme.bad()))));
        assert_ne!(theme.filled(), theme.block());

        assert!(header_text(&model, 140).contains(" 3 observability ▲1 |"));
        model.apply(Update::Alerts(Ok(Vec::new())));
        assert!(header_text(&model, 140).contains(" 3 observability |"));
        model.apply(Update::Alerts(Err("refused".to_string())));
        assert!(header_text(&model, 140).contains(" 3 observability |"));
    }

    #[test]
    fn each_health_mark_is_drawn_through_the_state_table() {
        let theme = Theme::new(Depth::Ansi16);
        let words = [
            ("metrics", "ok".to_string()),
            ("logs", "?".to_string()),
            ("alerts", "—".to_string()),
        ];
        let text = |short| {
            health_spans(&words, short, theme)
                .iter()
                .map(|span| span.content.to_string())
                .collect::<String>()
        };

        assert_eq!(text(false), "metrics ● logs ○ ? alerts ○ —");
        assert_eq!(text(true), "m● l○? a○—");
        let spans = health_spans(&words, false, theme);
        for (index, (_, word)) in words.iter().enumerate() {
            let state = state(word);
            let glyph = theme.glyph(state.mark);
            let shown = if state.role == Role::Good {
                glyph.to_string()
            } else {
                format!("{glyph} {word}")
            };
            assert_eq!(spans[2 * index + 1].content, shown);
            assert_eq!(spans[2 * index + 1].style, theme.role(state.role));
        }
    }

    #[test]
    fn a_health_that_is_not_good_shows_its_word_in_the_full_and_the_short_header() {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Alerts(Err("refused".to_string())));
        let words = health_words(&model);
        let text = |short| {
            health_spans(&words, short, theme())
                .iter()
                .map(|span| span.content.to_string())
                .collect::<String>()
        };

        assert_eq!(words[2].1, "?");
        assert!(text(false).ends_with(" alerts ○ ?"), "{}", text(false));
        assert!(text(true).ends_with(" a○?"), "{}", text(true));
        assert!(header_text(&model, 140).contains(" alerts ○ ?"));
        assert!(header_text(&model, 60).contains(" a○?"));
        model.apply(Update::Alerts(Ok(Vec::new())));
        let words = health_words(&model);
        let full = health_spans(&words, false, theme());
        let short = health_spans(&words, true, theme());
        assert_eq!(words[2].1, "ok");
        assert_eq!(full.last().unwrap().content, "●");
        assert_eq!(short.last().unwrap().content, "●");
    }

    fn located_with(settings: &str) -> Located {
        let environment =
            nobs_core::environment::read_environment(settings, "nobs-t-folder").unwrap();
        Located {
            dir: fixture("env-one"),
            kind: nobs_core::locate::Kind::Environment(environment),
        }
    }

    fn environment_model(settings: &str) -> Model {
        let lab = located_with(settings);
        let own = Stack {
            path: lab.dir.clone(),
            ..stack("a", &[])
        };
        devices_model_of(lab, vec![own])
    }

    #[test]
    fn the_services_dim_line_says_how_the_services_of_the_open_environment_run() {
        let hosted = |host: &str| {
            located_with(&format!(
                "[sot]\nbackend = \"infrahub\"\n[services]\nhost = \"{host}\"\n"
            ))
        };
        for (own, other) in [("compose", "external"), ("external", "compose")] {
            let lab = hosted(own);
            let stacks = vec![
                Stack {
                    path: lab.dir.clone(),
                    environment: Some(lab.environment()),
                    ..stack("one", &[])
                },
                Stack {
                    environment: Some(hosted(other).environment()),
                    ..stack("two", &[])
                },
            ];
            let mut model = devices_model_of(lab, stacks);
            press(&mut model, '2');

            assert_eq!(behind(&model)[1], own);
        }
    }

    #[test]
    fn the_services_dim_line_takes_the_word_of_the_open_environment_when_its_row_has_none() {
        for own in ["compose", "external"] {
            let lab = located_with(&format!(
                "[sot]\nbackend = \"infrahub\"\n[services]\nhost = \"{own}\"\n"
            ));
            let stacks = vec![
                Stack {
                    path: lab.dir.clone(),
                    ..stack("one", &[])
                },
                stack("two", &[]),
            ];
            let mut model = devices_model_of(lab, stacks);
            press(&mut model, '2');

            assert_eq!(behind(&model)[1], own);
        }
        let mut book = book_model();
        for row in ['j', 'k'] {
            pick_stack(&mut book, row);
            press(&mut book, '2');

            assert_eq!(behind(&book)[1], "compose", "a chapter, pressed {row}");
        }
    }

    fn behind_each(mut model: Model) -> Vec<String> {
        behind_each_from(&mut model)
    }

    fn behind_each_from(model: &mut Model) -> Vec<String> {
        ['1', '2', '3']
            .into_iter()
            .map(|key| {
                press(model, key);
                behind(model).join(" · ")
            })
            .collect()
    }

    #[test]
    fn the_dim_line_says_what_is_behind_each_workbench_from_the_environment() {
        let versions = environment_model(
            "[sot]\nbackend = \"infrahub\"\nversion = \"1.11\"\n\
             [observability]\nmetrics = { backend = \"prometheus\", version = \"2.53\" }\n\
             logs = { backend = \"loki\", version = \"3.1\" }\n\
             alerts = { backend = \"alertmanager\", version = \"0.27\" }\n\
             [services]\nhost = \"external\"\n",
        );
        let plain = environment_model("[sot]\nbackend = \"file\"\npath = \"lab_vars.yml\"\n");
        let up = nobs_core::status::SERVICES.len();

        assert_eq!(
            behind_each(versions),
            [
                "Infrahub 1.11 · 2 devices".to_string(),
                format!("services · external · {up} of {up} up"),
                "Prometheus 2.53 · Loki 3.1 · Alertmanager 0.27".to_string(),
            ]
        );
        let mut plain = plain;
        assert_eq!(
            behind_each_from(&mut plain),
            [
                "file lab_vars.yml · 2 devices".to_string(),
                format!("services · compose · {up} of {up} up"),
                "Prometheus · Loki · Alertmanager".to_string(),
            ]
        );
        plain.apply(Update::Services(0, defined(&[]), Ok(Vec::new())));
        press(&mut plain, '2');
        assert_eq!(behind(&plain), ["services", "compose"]);
        let mut lab = lab_devices_model();
        press(&mut lab, '3');
        assert_eq!(lab.workbench(), Workbench::Lab);
        assert_eq!(behind(&lab), ["topology", "containerlab/lab.yml"]);
    }

    #[test]
    fn the_dim_line_shows_the_asked_version_over_the_one_of_nobs_toml() {
        let mut model = environment_model(
            "[sot]\nbackend = \"file\"\npath = \"lab_vars.yml\"\n\
             [observability]\nmetrics = { backend = \"prometheus\", version = \"2.53\" }\n\
             logs = { backend = \"loki\", version = \"3.1\" }\n",
        );

        model.apply(Update::Version(Service::Metrics, "3.1.0".to_string()));

        assert_eq!(
            behind_each_from(&mut model)[2],
            "Prometheus 3.1 · Loki 3.1 · Alertmanager"
        );
    }

    #[test]
    fn untested_versions_are_said_once_each_in_the_run_line_and_not_as_an_error() {
        let mut model = environment_model("[sot]\nbackend = \"file\"\npath = \"lab_vars.yml\"\n");
        let said = "run  none  Prometheus 2.40.1 is not a version nobs was tested with (tested: 2.52, 3.14); Loki 3.0.0 is not a version nobs was tested with (tested: 3.1, 3.6)";

        model.apply(Update::Version(Service::Metrics, "2.40.1".to_string()));
        model.apply(Update::Version(Service::Logs, "3.0.0".to_string()));
        model.apply(Update::Version(Service::Metrics, "2.40.1".to_string()));
        model.apply(Update::Version(Service::Alerts, "0.26.0".to_string()));
        press(&mut model, 'j');

        let rows = drawn(&mut model, 240, 40);
        assert!(
            rows.iter().any(|row| row.contains(said)),
            "{}",
            rows.join("\n")
        );
        assert!(model.error().is_none());
        assert_eq!(model.notice(), None);
    }

    #[test]
    fn the_devices_dim_line_says_no_file_for_a_folder_without_one_and_leaves_out_a_missing_system()
    {
        let devices = |backend| {
            Model::new(Start {
                home: Workbench::Devices,
                chooser: false,
                backend,
                ..start(vec![stack("a", &[])])
            })
        };
        let no_file = devices(Some(Backend::NoFile));
        let none = devices(None);

        assert_eq!(no_file.workbench(), Workbench::Devices);
        assert_eq!(none.sot(), "none");
        assert_eq!(behind(&no_file), ["no file", "0 devices"]);
        assert_eq!(behind(&none), ["0 devices"]);
    }

    #[test]
    fn a_source_of_truth_in_a_file_or_without_one_has_no_infrahub_to_link() {
        let path = PathBuf::from("devices.yml");
        for backend in [Backend::File { path }, Backend::NoFile] {
            let model = Model::new(Start {
                home: Workbench::Devices,
                chooser: false,
                backend: Some(backend),
                ..start(vec![stack("a", &[("INFRAHUB_ADDRESS", "http://i:8000")])])
            });

            assert_eq!(systems_behind(&model), []);
        }
    }

    #[test]
    fn the_dim_line_loses_whole_pieces_from_the_end_and_keeps_the_hints() {
        let mut model = environment_model("[sot]\nbackend = \"infrahub\"\n");
        press(&mut model, '3');

        let rows = drawn(&mut model, 80, 15);

        assert_eq!(
            rows[1],
            " nobs-t-folder › observability › alerts  ·  Prometheus · Loki …  ? help  q quit"
        );
    }

    #[test]
    fn at_100_and_60_columns_the_trail_stays_whole_and_the_systems_text_is_cut_first() {
        let mut model = environment_model(
            "[sot]\nbackend = \"infrahub\"\n\
             [observability]\nmetrics = { backend = \"prometheus\", version = \"3.14.0\" }\n\
             logs = { backend = \"loki\", version = \"3.6.16\" }\n\
             alerts = { backend = \"alertmanager\", version = \"0.34.0\" }\n",
        );
        press(&mut model, '3');

        assert_eq!(
            drawn(&mut model, 100, 15)[1],
            " nobs-t-folder › observability › alerts  ·  Prometheus 3.14 · Loki 3.6 …             ? help  q quit"
        );
        assert_eq!(
            drawn(&mut model, 60, 15)[1],
            " nobs-t-folder › observability › alerts      ? help  q quit"
        );
    }

    fn trail_of(model: &Model) -> String {
        trail(model).join(" › ")
    }

    fn key(model: &mut Model, code: KeyCode) {
        handle(model, KeyEvent::new(code, KeyModifiers::NONE));
    }

    #[test]
    fn the_trail_on_the_devices_workbench_names_the_device_then_the_open_tab_then_the_entry() {
        let mut model = devices_model(environment_located("infrahub"));
        assert_eq!(trail_of(&model), "nobs-t-one › devices › srl1");
        key(&mut model, KeyCode::Tab);
        assert_eq!(trail_of(&model), "nobs-t-one › devices › srl1");
        key(&mut model, KeyCode::Enter);
        assert_eq!(trail_of(&model), "nobs-t-one › devices › srl1 › interfaces");
        key(&mut model, KeyCode::Tab);
        assert_eq!(trail_of(&model), "nobs-t-one › devices › srl1 › timeline");

        let mut model = popup_of(timeline_of(3));
        assert_eq!(
            trail_of(&model),
            "nobs-t-one › devices › srl1 › timeline › entry"
        );
        key(&mut model, KeyCode::Esc);
        assert_eq!(trail_of(&model), "nobs-t-one › devices › srl1 › timeline");

        assert_eq!(trail_of(&alerts_of(3)), "nobs-t-one › devices › a00");
    }

    #[test]
    fn the_trail_on_the_services_workbench_names_the_service_the_tab_and_the_sonda_details() {
        let mut model = stack_list(1, 1);
        let start = format!("{} › services", model.place().1);
        let service = model.services()[0].name.clone();
        assert_eq!(trail_of(&model), format!("{start} › {service}"));
        key(&mut model, KeyCode::Enter);
        assert_eq!(trail_of(&model), format!("{start} › {service} › overview"));
        key(&mut model, KeyCode::Tab);
        assert_eq!(trail_of(&model), format!("{start} › {service} › logs"));
        press(&mut model, 'o');
        assert_eq!(trail_of(&model), format!("{start} › run"));

        let mut model = sonda_of(2);
        assert_eq!(trail_of(&model), "a › services › sonda-server › scenarios");
        key(&mut model, KeyCode::Enter);
        assert_eq!(
            trail_of(&model),
            "a › services › sonda-server › scenarios › details"
        );
        key(&mut model, KeyCode::Esc);
        assert_eq!(trail_of(&model), "a › services › sonda-server › scenarios");
    }

    #[test]
    fn the_trail_in_the_lab_names_the_chapter_then_the_node_or_the_overview() {
        let mut model = nodes_of(2);
        let start = format!("{} › lab", model.place().1);
        assert_eq!(model.focus(), Focus::Tabs);
        assert_eq!(trail_of(&model), format!("{start} › ch1 › n01"));
        key(&mut model, KeyCode::Esc);
        assert_eq!(trail_of(&model), format!("{start} › ch1"));
        key(&mut model, KeyCode::Tab);
        key(&mut model, KeyCode::Tab);
        assert_eq!(model.focus(), Focus::Lines);
        assert_eq!(trail_of(&model), format!("{start} › ch1 › overview"));
    }

    #[test]
    fn the_trail_on_the_observability_workbench_names_the_view() {
        let mut model = moved(devices_model(environment_located("infrahub")), '3', 1);
        assert_eq!(trail_of(&model), "nobs-t-one › observability › alerts");
        key(&mut model, KeyCode::Tab);
        assert_eq!(trail_of(&model), "nobs-t-one › observability › logs");
        key(&mut model, KeyCode::Tab);
        assert_eq!(trail_of(&model), "nobs-t-one › observability › metrics");
    }

    #[test]
    fn the_chooser_has_no_trail() {
        let mut model = chooser_of_three();
        assert!(trail(&model).is_empty());
        assert_eq!(
            drawn(&mut model, 100, 30)[1],
            " choose an environment, or q to quit"
        );
    }

    #[test]
    fn only_the_first_chooser_says_that_this_folder_has_no_environment() {
        let mut first = Model::new(start(vec![sonda_stack()]));
        let mut reopened = opened("a");
        press(&mut reopened, 'e');
        assert!(reopened.chooser_reopened());

        assert_eq!(
            drawn(&mut first, 60, 15)[1],
            " no environment in this folder: choose one, or q to quit"
        );
        assert_eq!(
            drawn(&mut reopened, 60, 15)[1],
            " choose an environment, or q to quit"
        );
    }

    #[test]
    fn the_first_chooser_says_what_its_list_holds() {
        let readable = || stack("packt", &[]);
        let refused = || refused_stack("old-lab");
        let open = "no environment open";
        for (rows, top, dim) in [
            (
                vec![readable(), refused(), sonda_stack()],
                open,
                " choose an environment, or q to quit",
            ),
            (
                vec![refused(), sonda_stack()],
                open,
                " no nobs.toml here can be read: choose a row, or q to quit",
            ),
            (
                vec![sonda_stack()],
                "no environment here",
                " no environment in this folder: choose one, or q to quit",
            ),
        ] {
            let screen = drawn(&mut Model::new(start(rows)), 60, 15);
            assert!(
                screen[0].starts_with(&format!(" nobs   {top}  ")),
                "{}",
                screen[0]
            );
            assert_eq!(screen[1], dim);
        }

        let sonda_among = |rows| {
            Model::new(Start {
                chooser: false,
                ..start(rows)
            })
        };
        for (mut model, top) in [
            (
                opened_among(vec![readable(), refused(), sonda_stack()]),
                "environment packt",
            ),
            (sonda_among(vec![sonda_stack(), refused()]), "sonda only"),
            (sonda_among(vec![sonda_stack()]), "sonda only"),
        ] {
            press(&mut model, 'e');
            assert!(model.chooser_reopened());
            let screen = drawn(&mut model, 60, 15);
            assert!(
                screen[0].starts_with(&format!(" nobs   {top} ")),
                "{}",
                screen[0]
            );
            assert_eq!(screen[1], " choose an environment, or q to quit");
        }
    }

    #[test]
    fn the_keys_box_names_the_chooser_or_the_workbench_it_is_over() {
        let reopened = || {
            let mut model = opened("a");
            press(&mut model, 'e');
            assert!(model.chooser_reopened());
            model
        };
        let devices = || devices_model(environment_located("infrahub"));
        let cases: [(&dyn Fn() -> Model, &str); 4] = [
            (&chooser_of_three, " keys  chooser "),
            (&reopened, " keys  chooser "),
            (&|| opened("a"), " keys  services workbench "),
            (&devices, " keys  devices workbench "),
        ];
        for (build, title) in cases {
            for (width, height) in SIZES {
                let mut model = build();
                for all in [false, true] {
                    press(&mut model, '?');
                    assert!(model.help());
                    assert_eq!(model.help_all(), all);
                    let screen = drawn(&mut model, width, height);
                    let top = row_with(&screen, " keys  ");
                    assert!(
                        top.contains(&format!("╭{title}─")),
                        "{title:?} at {width}x{height}, all keys {all}: {top}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_trail_leads_the_dim_line_and_the_rest_follows_after_a_dot() {
        let mut model = devices_model(environment_located("infrahub"));
        key(&mut model, KeyCode::Enter);
        let wide = drawn(&mut model, 100, 30);
        assert!(
            wide[1]
                .starts_with(" nobs-t-one › devices › srl1 › overview  ·  Infrahub · 2 devices "),
            "{}",
            wide[1]
        );
        assert!(wide[1].ends_with("? help  q quit"), "{}", wide[1]);

        model.set_theme(Theme::new(Depth::NoColor).with_ascii(true));
        let ascii = drawn(&mut model, 100, 30);
        assert!(
            ascii[1]
                .starts_with(" nobs-t-one > devices > srl1 > overview  ·  Infrahub · 2 devices"),
            "{}",
            ascii[1]
        );
    }

    #[test]
    fn at_60_columns_the_trail_wins_and_loses_whole_pieces_from_its_start_when_it_does_not_fit() {
        let mut model = devices_model(environment_located("infrahub"));
        key(&mut model, KeyCode::Enter);
        let narrow = drawn(&mut model, 60, 15);
        assert!(
            narrow[1].starts_with(" nobs-t-one › devices › srl1 › overview "),
            "{}",
            narrow[1]
        );
        assert!(!narrow[1].contains('·'), "{}", narrow[1]);
        assert!(narrow[1].ends_with("? help  q quit"), "{}", narrow[1]);

        let mut model = popup_of(timeline_of(3));
        let narrow = drawn(&mut model, 60, 15);
        assert!(
            narrow[1].starts_with(" … devices › srl1 › timeline › entry "),
            "{}",
            narrow[1]
        );
        assert!(narrow[1].ends_with("? help  q quit"), "{}", narrow[1]);
    }

    fn opens_mark(rows: &[String], name: &str) -> bool {
        let boxed: Vec<&str> = rows
            .iter()
            .map(|row| row.trim_start())
            .filter(|row| row.starts_with('│'))
            .collect();
        let row = boxed
            .iter()
            .find(|row| {
                row.split("││")
                    .next()
                    .is_some_and(|left| left.contains(name))
            })
            .or_else(|| boxed.iter().find(|row| row.contains(name)))
            .unwrap_or_else(|| panic!("{name}\n{}", rows.join("\n")));
        let at = row.find(name).unwrap();
        row[at..]
            .split('│')
            .next()
            .unwrap()
            .trim_end()
            .ends_with('›')
    }

    fn assert_marks(mut model: Model, names: &[&str], marked: &[bool]) {
        let rows = drawn(&mut model, 100, 30);
        let found: Vec<bool> = names.iter().map(|name| opens_mark(&rows, name)).collect();
        assert_eq!(found, marked, "{names:?}\n{}", rows.join("\n"));
    }

    fn with_alerts(mut model: Model) -> Model {
        model.apply(Update::Alerts(Ok(vec![
            alert("srl1", "a00", "2026-11-09T13:59:00Z"),
            alert("ghost", "g00", "2026-11-09T13:58:00Z"),
        ])));
        model
    }

    fn devices_with_alerts() -> Model {
        with_alerts(devices_model(environment_located("infrahub")))
    }

    fn observability_with_alerts() -> Model {
        moved(devices_with_alerts(), '3', 1)
    }

    fn logs_of_two_devices() -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        let labelled = |device: &str, seconds: i64, text: &str| {
            (
                [("device".to_string(), device.to_string())].into(),
                log_line(seconds, text),
            )
        };
        model.apply(Update::LabLogs(Ok(vec![
            labelled("srl1", 1, "lab known"),
            labelled("ghost", 2, "lab ghost"),
        ])));
        press(&mut model, '3');
        press(&mut model, ']');
        press(&mut model, 'f');
        press(&mut model, 'k');
        model
    }

    fn stack_tabs_of_two() -> Model {
        stack_tabs(2)
    }

    fn stack_list_of_two() -> Model {
        stack_list(1, 2)
    }

    fn lab_of_two() -> Model {
        lab_bench(2)
    }

    fn nodes_of_two() -> Model {
        nodes_of(2)
    }

    fn sonda_of_three() -> Model {
        sonda_of(3)
    }

    fn timeline_of_three() -> Model {
        timeline_of(3)
    }

    fn metrics_view_rows() -> Model {
        on_view(Tab::Metrics)
    }

    #[test]
    fn a_chooser_row_and_a_service_row_end_with_the_open_mark_and_nothing_else_has_one() {
        let mut chooser = chooser_of_three();
        let rows = drawn(&mut chooser, 100, 30);
        assert_eq!(
            ["s01", "s02", "s03"].map(|name| opens_mark(&rows, name)),
            [true; 3]
        );
        let marks: usize = rows.iter().map(|row| row.matches('›').count()).sum();
        assert_eq!(marks, 3, "{}", rows.join("\n"));

        assert_marks(
            stack_list_of_two(),
            &["s01", "s02", "SERVICE"],
            &[true, true, false],
        );
    }

    #[test]
    fn the_services_overview_rows_end_with_the_open_mark_only_while_they_open_logs() {
        let model = stack_tabs_of_two();
        let names: Vec<String> = model
            .services()
            .iter()
            .map(|row| row.name.clone())
            .collect();
        assert!(model.can_open_logs());
        assert_marks(
            model,
            &[&names[0], &names[1], "SERVICE"],
            &[true, true, false],
        );
    }

    #[test]
    fn sonda_scenario_rows_end_with_the_open_mark_and_the_header_has_none() {
        assert_marks(
            sonda_of_three(),
            &["n00", "n01", "n02", "NAME"],
            &[true, true, true, false],
        );
    }

    #[test]
    fn a_device_row_and_an_alert_row_of_a_known_device_end_with_the_open_mark_and_others_have_none()
    {
        assert_marks(
            devices_with_alerts(),
            &["srl1", "srl2", "▲ a00", "▲ g00", "HLTH"],
            &[true, true, true, false, false],
        );
    }

    #[test]
    fn timeline_rows_end_with_the_open_mark() {
        assert_marks(
            timeline_of_three(),
            &["line 00", "line 01", "line 02"],
            &[true; 3],
        );
    }

    #[test]
    fn lab_chapter_rows_end_with_the_open_mark_and_node_rows_have_none() {
        assert_marks(lab_of_two(), &["ch1", "ch2"], &[true, true]);
        assert_marks(
            nodes_of_two(),
            &["n01", "n02", "KIND"],
            &[false, false, false],
        );
    }

    #[test]
    fn observability_rows_end_with_the_open_mark_only_when_they_open_a_known_device() {
        assert_marks(
            observability_with_alerts(),
            &["a00", "g00", "SEVERITY"],
            &[true, false, false],
        );
        assert_marks(
            logs_of_two_devices(),
            &["lab known", "lab ghost"],
            &[true, false],
        );
        assert_marks(
            metrics_view_rows(),
            &["srl1", "srl2", "INTERFACES"],
            &[true, true, false],
        );
    }

    #[test]
    fn the_open_mark_of_the_selected_row_says_whether_go_in_changes_the_place() {
        let place = |model: &Model| {
            format!(
                "{:?}",
                (
                    model.chooser(),
                    model.workbench(),
                    model.focus(),
                    model.tab(),
                    model.popup(),
                    model.logs_open()
                )
            )
        };
        let places: [(Build, char, Vec<String>); 11] = [
            (
                chooser_of_three,
                'j',
                ["s01", "s02", "s03"].map(String::from).to_vec(),
            ),
            (
                stack_list_of_two,
                'j',
                ["s01", "s02"].map(String::from).to_vec(),
            ),
            (
                stack_tabs_of_two,
                'j',
                stack_tabs_of_two()
                    .services()
                    .iter()
                    .map(|row| row.name.clone())
                    .collect(),
            ),
            (
                sonda_of_three,
                'j',
                ["n00", "n01", "n02"].map(String::from).to_vec(),
            ),
            (
                devices_with_alerts,
                'j',
                ["srl1", "srl2", "a00", "g00"].map(String::from).to_vec(),
            ),
            (
                timeline_of_three,
                'j',
                ["line 00", "line 01", "line 02"].map(String::from).to_vec(),
            ),
            (lab_of_two, 'j', ["ch1", "ch2"].map(String::from).to_vec()),
            (nodes_of_two, 'j', ["n01", "n02"].map(String::from).to_vec()),
            (
                observability_with_alerts,
                'j',
                ["a00", "g00"].map(String::from).to_vec(),
            ),
            (
                logs_of_two_devices,
                'j',
                ["lab ghost", "lab known"].map(String::from).to_vec(),
            ),
            (
                metrics_view_rows,
                'j',
                ["srl1", "srl2"].map(String::from).to_vec(),
            ),
        ];
        for (build, step, names) in places {
            for (at, name) in names.iter().enumerate() {
                let mut model = moved(build(), step, at);
                let rows = drawn(&mut model, 100, 30);
                let marked = opens_mark(&rows, name);
                let (before, path) = (place(&model), trail(&model));
                let first_chooser = model.chooser() && !model.chooser_reopened();
                key(&mut model, KeyCode::Right);
                assert_eq!(
                    marked,
                    model.take_pick().is_some() || place(&model) != before,
                    "{name}: {before}\n{}",
                    rows.join("\n")
                );
                if marked && !first_chooser {
                    let deeper = trail(&model);
                    assert_ne!(deeper, path, "{name}");
                }
            }
        }
    }

    fn alert_names(rows: &[String], names: &[&'static str]) -> Vec<&'static str> {
        rows.iter()
            .filter_map(|row| names.iter().find(|name| row.contains(*name)).copied())
            .collect()
    }

    fn requests(commands: &[Command]) -> Vec<&Command> {
        commands
            .iter()
            .filter(|command| matches!(command, Command::Ask(..) | Command::Refresh))
            .collect()
    }

    #[test]
    fn the_table_lists_the_alerts_of_the_box_in_its_order_and_a_new_alert_needs_no_request() {
        let names = ["nobs-t-mike", "nobs-t-alpha", "nobs-t-zulu", "nobs-t-bravo"];
        let first = vec![
            alert("srl1", names[2], "2026-11-09T13:51:32Z"),
            alert("srl1", names[0], "2026-11-09T13:53:32Z"),
            alert("srl2", names[1], "2026-11-09T13:52:32Z"),
        ];
        let mut model = devices_model(environment_located("infrahub"));
        let answered = model.apply(Update::Alerts(Ok(first.clone())));
        let screen = drawn(&mut model, 100, 30);
        let separator = screen
            .iter()
            .position(|row| row.contains(" alerts 3 "))
            .unwrap();
        let left: Vec<String> = screen[separator + 1..]
            .iter()
            .map(|row| row.chars().take(usize::from(LEFT_DEVICES)).collect())
            .collect();
        let in_the_box = alert_names(&left, &names);
        let table = |model: &mut Model| {
            let screen = drawn(model, 100, 30);
            let end = screen.iter().position(|row| row.starts_with('├')).unwrap();
            alert_names(&screen[..end], &names)
        };

        let switched = handle(
            &mut model,
            KeyEvent::new(KeyCode::Char('3'), KeyModifiers::NONE),
        );
        let in_the_table = table(&mut model);
        let newer = alert("srl2", names[3], "2026-11-09T13:54:32Z");
        let grown = model.apply(Update::Alerts(Ok([newer]
            .into_iter()
            .chain(first)
            .collect())));
        let moved = handle(
            &mut model,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE),
        );

        assert_eq!(in_the_box, [names[0], names[1], names[2]]);
        assert_eq!(in_the_table, in_the_box);
        assert_eq!(table(&mut model), [names[3], names[0], names[1], names[2]]);
        assert_eq!(requests(&answered), Vec::<&Command>::new());
        assert_eq!(requests(&switched), Vec::<&Command>::new());
        assert_eq!(requests(&grown), Vec::<&Command>::new());
        assert_eq!(requests(&moved), Vec::<&Command>::new());
    }

    #[test]
    fn the_lower_box_follows_the_selection_and_the_selection_stays_on_its_alert_when_the_list_changes(
    ) {
        let older = [
            alert("srl1", "nobs-t-first", "2026-11-09T13:53:32Z"),
            alert("srl2", "nobs-t-second", "2026-11-09T13:52:32Z"),
        ];
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Alerts(Ok(older.to_vec())));
        press(&mut model, '3');

        let at_first = lower_box_title(&mut model);
        press(&mut model, 'j');
        let after_j = lower_box_title(&mut model);
        let newer = alert("srl1", "nobs-t-newest", "2026-11-09T13:54:32Z");
        model.apply(Update::Alerts(Ok([newer]
            .into_iter()
            .chain(older)
            .collect())));
        let after_newer = lower_box_title(&mut model);

        assert!(at_first.starts_with("├ nobs-t-first  srl1 ─"), "{at_first}");
        assert!(after_j.starts_with("├ nobs-t-second  srl2 ─"), "{after_j}");
        assert!(
            after_newer.starts_with("├ nobs-t-second  srl2 ─"),
            "{after_newer}"
        );
    }

    fn lower_box_title(model: &mut Model) -> String {
        drawn(model, 100, 30)
            .into_iter()
            .find(|row| row.starts_with('├'))
            .unwrap_or_default()
    }

    fn titles_across_a_failed_poll_and_a_newer_alert(filter: &str) -> (String, String) {
        let older = [
            alert("srl1", "nobs-t-first", "2026-11-09T13:53:32Z"),
            alert("srl2", "nobs-t-second", "2026-11-09T13:52:32Z"),
            alert("srl2", "nobs-t-third", "2026-11-09T13:51:32Z"),
        ];
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Alerts(Ok(older.to_vec())));
        press(&mut model, '3');
        if !filter.is_empty() {
            press(&mut model, '/');
            filter.chars().for_each(|letter| press(&mut model, letter));
            handle(
                &mut model,
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            );
        }
        press(&mut model, 'j');
        let before = lower_box_title(&mut model);
        model.apply(Update::Alerts(Err("refused".to_string())));
        let newer = alert("srl2", "nobs-t-newest", "2026-11-09T13:54:32Z");
        model.apply(Update::Alerts(Ok([newer]
            .into_iter()
            .chain(older)
            .collect())));
        (before, lower_box_title(&mut model))
    }

    #[test]
    fn under_a_filter_the_lower_box_keeps_its_alert_across_a_failed_poll_and_a_newer_alert() {
        let (before, after) = titles_across_a_failed_poll_and_a_newer_alert("srl2");

        assert!(before.starts_with("├ nobs-t-third  srl2 ─"), "{before}");
        assert_eq!(after, before);
    }

    #[test]
    fn the_lower_box_keeps_its_alert_across_a_failed_poll_and_a_newer_alert() {
        let (before, after) = titles_across_a_failed_poll_and_a_newer_alert("");

        assert!(before.starts_with("├ nobs-t-second  srl2 ─"), "{before}");
        assert_eq!(after, before);
    }

    #[test]
    fn the_observability_key_line_offers_enter_only_on_an_alert_of_a_device_of_the_lab_and_gives_way_to_a_focused_run_pane(
    ) {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Alerts(Ok(vec![
            alert(
                "nobs-t-elsewhere",
                "BgpSessionNotUp",
                "2026-11-09T13:53:32Z",
            ),
            alert("srl1", "BgpSessionNotUp", "2026-11-09T13:52:32Z"),
        ])));
        press(&mut model, '3');

        let elsewhere = key_line(&model, 100);
        press(&mut model, 'j');
        let in_the_lab = key_line(&model, 100);
        press(&mut model, 'o');
        model.set_run_view(Some(RunMeasure {
            overflow: 0,
            cut_rows: 0,
        }));
        let beside_the_run_pane = key_line(&model, 100);

        assert_eq!(
            elsewhere,
            [" Tab next view  [ ] view  - + time window  j/k move  a actions  ? help"]
        );
        assert_eq!(
            in_the_lab,
            [" Tab next view  [ ] view  Enter open the device  - + time window  a actions  ? help"]
        );
        assert_eq!(beside_the_run_pane, [" Esc fold  a actions  ? help"]);
    }

    #[test]
    fn the_logs_view_key_line_offers_enter_only_on_a_paused_line_of_a_device_of_the_lab() {
        let mut model = devices_model(environment_located("infrahub"));
        let line = |device: &str, nanoseconds: i64, text: &str| {
            (
                [("device".to_string(), device.to_string())].into(),
                nobs_core::loki::Line {
                    nanoseconds,
                    text: text.to_string(),
                },
            )
        };
        model.apply(Update::LabLogs(Ok(vec![
            line("srl1", 2, "bgp up"),
            line("nobs-t-elsewhere", 1, "link down"),
        ])));
        press(&mut model, '3');
        press(&mut model, ']');

        let following = key_line(&model, 100);
        press(&mut model, 'f');
        let in_the_lab = key_line(&model, 100);
        press(&mut model, 'j');
        let elsewhere = key_line(&model, 100);

        assert_eq!(
            following,
            [" Tab next view  [ ] view  - + time window  f pause  a actions  ? help"]
        );
        assert_eq!(
            in_the_lab,
            [" Tab next view  Enter open the device  [ ] view  - + time window  a actions  ? help"]
        );
        assert_eq!(
            elsewhere,
            [" Tab next view  [ ] view  - + time window  f follow  a actions  ? help"]
        );
    }

    #[test]
    fn the_run_line_hint_says_what_o_does_now() {
        let mut folded_open = 0;
        let mut under_a_box = 0;
        for Walked {
            label, model, rows, ..
        } in walk()
        {
            let run_line = rows.iter().find(|row| row.starts_with(" run  "));
            let Some(run_line) = run_line.filter(|_| pane_inside(&rows).is_none()) else {
                continue;
            };
            let screen = rows.join("\n");
            if model.run_pane() && open_box(&model).is_some() {
                under_a_box += 1;
                assert!(!run_line.contains("Esc fold"), "{label}\n{screen}");
                continue;
            }
            let hint = if model.run_pane() {
                "Esc fold"
            } else {
                "o open"
            };
            folded_open += usize::from(model.run_pane());

            assert!(run_line.ends_with(hint), "{label}\n{screen}");
        }
        assert!(folded_open > 0);
        assert!(under_a_box > 0);
    }

    #[test]
    fn the_filter_line_moves_a_hint_that_does_not_fit_whole_to_the_next_row() {
        let mut model = devices_bench();
        press(&mut model, '/');
        let text = "s".repeat(44);
        text.chars().for_each(|typed| press(&mut model, typed));

        assert_eq!(
            key_line(&model, 60),
            [
                format!(" filter: {text}"),
                " Enter keep  Esc clear".to_string()
            ]
        );
    }

    #[test]
    fn a_long_notice_wraps_whole_onto_the_key_rows() {
        for (width, height) in SIZES {
            let mut model = lab_bench(2);
            press(&mut model, 'X');
            press(&mut model, 'y');
            press(&mut model, 'U');
            let notice = model.notice().unwrap().replace(NO_BREAK, " ");

            let rows = drawn(&mut model, width, height);

            let keys = key_line(&model, usize::from(width));
            let shown: Vec<&str> = rows[rows.len() - keys.len()..]
                .iter()
                .map(|row| row.trim())
                .collect();
            assert_eq!(shown.join(" "), notice, "{width}x{height}");
        }
    }

    #[test]
    fn a_long_command_line_shows_whole_above_the_last_line_or_leaves_the_pane_to_the_output() {
        let run = Run {
            words: "lab deploy -s ch1".to_string(),
            command: format!(
                "--environment /home/me/{}book-lab lab deploy -s ch1",
                "labs/".repeat(40)
            ),
            target: Target::Chapter(0),
            lines: vec![REFUSAL.to_string()],
            output: None,
            hands_back: actions::HandsBack::Nothing,
            started: Instant::now(),
            ended: None,
            state: RunState::Running,
            typed: false,
            asked: false,
        };
        let command = command_rows(&run, 58);
        let refusal = wrapped(REFUSAL, 58);
        let rows = |height| -> Vec<String> {
            run_rows(&run, 58, height, theme())
                .iter()
                .map(ToString::to_string)
                .collect()
        };

        assert!(command.len() >= 4);
        assert_eq!(refusal.len(), 3);
        let short = rows(command.len() + 2);
        assert_eq!(short[..], refusal[..]);
        let tall = rows(command.len() + 3);
        assert_eq!(tall[..command.len()], command[..]);
        assert_eq!(tall[command.len()..], refusal[..]);
    }

    #[test]
    fn the_run_pane_grows_past_half_only_to_keep_the_last_line_and_leaves_the_workbench_its_least()
    {
        let run = |lines: Vec<String>, state| Run {
            words: "lab deploy -s ch1".to_string(),
            command: "--environment /home/me/labs/observability/book-lab lab deploy -s ch1"
                .to_string(),
            target: Target::Chapter(0),
            lines,
            output: None,
            hands_back: actions::HandsBack::Nothing,
            started: Instant::now(),
            ended: None,
            state,
            typed: false,
            asked: false,
        };
        let refused = run(vec![REFUSAL.to_string()], RunState::Ended(End::Exited(1)));
        let running = run(
            (0..10).map(|line| format!("line {line}")).collect(),
            RunState::Running,
        );
        let last_line = |rows: usize| {
            let line = (0..rows).map(|row| row.to_string().repeat(58)).collect();
            run(vec![line], RunState::Running)
        };

        assert_eq!(command_rows(&refused, 58).len(), 2);
        assert_eq!(pane_height(Some(&refused), 58, 11, 3, None), 5);
        assert_eq!(pane_height(Some(&refused), 58, 12, 3, None), 6);
        assert_eq!(pane_height(Some(&running), 58, 11, 3, None), 5);
        assert_eq!(pane_height(Some(&refused), 98, 26, 3, None), 9);
        assert_eq!(pane_height(Some(&refused), 98, 27, 3, None), 9);
        assert_eq!(pane_height(Some(&last_line(5)), 58, 11, 3, None), 7);
        assert_eq!(pane_height(Some(&last_line(6)), 58, 11, 3, None), 8);
        assert_eq!(pane_height(Some(&last_line(6)), 58, 12, 3, None), 8);
        assert_eq!(pane_height(Some(&last_line(7)), 58, 12, 3, None), 9);
        assert_eq!(pane_height(Some(&refused), 58, 11, 7, None), 4);
        assert_eq!(pane_height(Some(&running), 98, 26, 7, None), 9);
        assert_eq!(pane_height(Some(&last_line(7)), 58, 12, 7, None), 5);
        assert_eq!(pane_height(None, 58, 11, 9, None), 2);
        let newest: Vec<String> = run_rows(&last_line(7), 58, 7, theme())
            .iter()
            .map(ToString::to_string)
            .collect();
        let seven: Vec<String> = (0..7).map(|row| row.to_string().repeat(58)).collect();
        assert_eq!(newest, seven);
    }

    #[test]
    fn the_device_alerts_row_with_a_firing_alert_ends_at_a_whole_fact() {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Alerts(Ok(vec![alert(
            "srl1",
            "BgpSessionNotUp",
            "2026-11-09T13:53:32Z",
        )])));

        let rows = painted(28, 10, |frame| device_overview(frame, frame.area(), &model));

        let alerts = rows.iter().find(|row| row.starts_with("▲")).unwrap();
        assert_eq!(alerts, "▲ BgpSessionNotUp …");
    }

    #[test]
    fn the_interfaces_summary_row_ends_at_a_whole_fact() {
        let model = devices_model(environment_located("infrahub"));

        let rows = painted(20, 10, |frame| {
            device_interfaces(frame, frame.area(), &model, false)
        });

        assert_eq!(rows[9], "4 interfaces …");
    }

    #[test]
    fn the_interfaces_footer_of_a_device_with_one_interface_says_1_interface() {
        let mut model = devices_model(environment_located("infrahub"));
        let mut list = model.devices().to_vec();
        list[0].interfaces.truncate(1);
        model.apply(Update::Devices(Ok(list)));
        assert_eq!(model.interfaces().len(), 1);

        let rows = painted(30, 10, |frame| {
            device_interfaces(frame, frame.area(), &model, false)
        });

        assert_eq!(rows[9], "1 interface  0 differs");
    }

    type Build = fn() -> Model;

    fn many_stacks(count: usize) -> Vec<Stack> {
        (1..=count)
            .map(|index| stack(&format!("s{index:02}"), &[]))
            .collect()
    }

    fn moved(mut model: Model, key: char, times: usize) -> Model {
        for _ in 0..times {
            press(&mut model, key);
        }
        model
    }

    fn focus_tabs(model: &mut Model) {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let tab = model.tab();
        let inward = if model.workbench() == Workbench::Lab {
            KeyCode::Tab
        } else {
            KeyCode::Enter
        };
        handle(model, key(inward));
        if model.workbench() == Workbench::Devices {
            while model.tab() != tab {
                handle(model, key(KeyCode::Tab));
            }
        }
    }

    fn stacks_of(count: usize) -> Model {
        let mut model = opened_among(many_stacks(count));
        model.apply(Update::Services(0, names(count), Ok(Vec::new())));
        model
    }

    fn services_of(count: usize) -> Model {
        let mut model = opened("packt");
        model.apply(Update::Services(0, names(count), Ok(Vec::new())));
        focus_tabs(&mut model);
        model
    }

    fn devices_of(count: usize) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        let first = model.devices()[0].clone();
        let list = (1..=count)
            .map(|index| {
                let mut device = first.clone();
                device.name = format!("d{index:02}");
                device
            })
            .collect();
        model.apply(Update::Devices(Ok(list)));
        model
    }

    fn alerts_of(count: usize) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        let alerts = (0..count)
            .map(|index| {
                let starts_at = format!("2026-11-09T13:{:02}:00Z", 59 - index);
                alert("srl1", &format!("a{index:02}"), &starts_at)
            })
            .collect();
        model.apply(Update::Alerts(Ok(alerts)));
        moved(model, 'j', 2)
    }

    fn timeline_of(count: usize) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        let lines = (0..count)
            .map(|index| nobs_core::loki::Line {
                nanoseconds: 0,
                text: format!("line {index:02}"),
            })
            .collect();
        model.apply(Update::DeviceLogs("srl1".to_string(), Ok(lines)));
        open_tab(&mut model, Tab::Timeline);
        focus_tabs(&mut model);
        model
    }

    fn scenarios(count: usize) -> String {
        let rows: Vec<String> = (0..count)
            .map(|index| {
                format!(
                    r#"{{"id":"id{index:02}","name":"n{index:02}","state":"running","elapsed_secs":1,"degraded":false}}"#
                )
            })
            .collect();
        format!(r#"{{"scenarios":[{}]}}"#, rows.join(","))
    }

    fn sonda_of(count: usize) -> Model {
        let mut model = opened("a");
        model.apply(every_service_up(0));
        model.apply(Update::Sonda(data::Update {
            at: Instant::now(),
            list: Ok(scenarios(count)),
            selected: None,
        }));
        open_tab(&mut model, Tab::Sonda);
        focus_tabs(&mut model);
        model
    }

    fn nodes_of(count: usize) -> Model {
        let mut model = lab_bench(1);
        let nodes = (1..=count)
            .map(|index| NodeRow {
                name: format!("n{index:02}"),
                kind: "nokia_srlinux".to_string(),
                state: Some("running".to_string()),
            })
            .collect();
        model.apply(Update::Nodes(Ok(nodes)));
        focus_tabs(&mut model);
        model
    }

    fn interfaces_of(count: usize) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        let mut list = model.devices().to_vec();
        let first = list[0].interfaces[0].clone();
        list[0].interfaces = (1..=count)
            .map(|index| {
                let mut interface = first.clone();
                interface.name = format!("e{index:02}");
                interface
            })
            .collect();
        model.apply(Update::Devices(Ok(list)));
        open_tab(&mut model, Tab::Interfaces);
        focus_tabs(&mut model);
        model
    }

    fn sessions_of(count: usize) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        let mut list = model.devices().to_vec();
        let first = list[0].sessions[0].clone();
        list[0].sessions = (1..=count)
            .map(|index| {
                let mut session = first.clone();
                session.peer = format!("p{index:02}");
                session
            })
            .collect();
        model.apply(Update::Devices(Ok(list)));
        model.apply(Update::Metrics(Ok(peer_samples(1.0))));
        focus_tabs(&mut model);
        model
    }

    #[test]
    fn a_busy_device_overview_at_60x15_keeps_the_reach_fact() {
        let mut model = sessions_of(12);
        let reach = match model.environment().unwrap().devices.reach {
            nobs_core::environment::Reach::Simulated => "simulated",
            nobs_core::environment::Reach::Ssh => "ssh",
        };
        let rows = drawn(&mut model, 60, 15);
        assert!(
            rows.iter()
                .any(|row| row.contains(&format!("reach        {reach}"))),
            "{}",
            rows.join("\n")
        );
    }

    #[test]
    fn the_device_overview_moves_by_one_line_and_says_how_many_lines_are_hidden() {
        let mut model = sessions_of(12);
        let turn = |model: &mut Model, key: char, times: usize| {
            for _ in 0..times {
                press(model, key);
            }
            let rows = drawn(model, 60, 15);
            model.set_overview_overflow(overview_overflow(model, Rect::new(0, 0, 60, 15)));
            let right: Vec<String> = rows
                .iter()
                .map(|row| row.chars().skip(usize::from(LEFT_NARROW)).collect())
                .collect();
            assert!(
                right.iter().all(|row| !row.contains('>')),
                "{}",
                rows.join("\n")
            );
            rows.join("\n")
        };
        let steps = [
            ('j', 0, "↓14", "kind ", true),
            ('j', 1, "↑1 ↓13", "kind ", false),
            ('j', 20, "↑14", "││ none", true),
            ('k', 1, "↑13 ↓1", "││ none", false),
        ];
        for (key, times, mark, line, shown) in steps {
            let screen = turn(&mut model, key, times);

            let edge = format!("─ {mark} ─╯");
            assert!(screen.contains(&edge), "{key} {times}: {edge}\n{screen}");
            assert_eq!(
                screen.contains(line),
                shown,
                "{key} {times}: {line}\n{screen}"
            );
        }
    }

    fn tabbed(mut model: Model, times: usize) -> Model {
        for _ in 0..times {
            focus_tabs(&mut model);
        }
        model
    }

    fn on_view(tab: Tab) -> Model {
        let mut model = moved(devices_bench(), '3', 1);
        while model.tab() != tab {
            press(&mut model, ']');
        }
        model
    }

    #[test]
    fn the_rows_of_each_box_at_60x15_and_100x30() {
        let boxes: [(&str, Holder, Build, usize, usize); 24] = [
            (
                "chooser",
                Holder::Chooser,
                || Model::new(start(many_stacks(4))),
                4,
                4,
            ),
            (
                "keys",
                Holder::Keys,
                || moved(devices_bench(), '?', 1),
                7,
                9,
            ),
            ("entry", Holder::Entry, boxed_entry, 3, 18),
            ("services", Holder::Services, services_bench, 8, 23),
            ("chapters", Holder::Chapters, || lab_bench(2), 2, 2),
            ("nodes", Holder::Nodes, || tabbed(lab_bench(2), 1), 4, 19),
            (
                "lab overview",
                Holder::Overview,
                || tabbed(lab_bench(2), 2),
                7,
                22,
            ),
            (
                "services overview",
                Holder::Pane,
                || tabbed(services_bench(), 1),
                6,
                21,
            ),
            (
                "service log",
                Holder::Pane,
                || services_log_of(forty_lines()),
                7,
                22,
            ),
            (
                "device overview",
                Holder::Pane,
                || tabbed(devices_bench(), 1),
                7,
                22,
            ),
            ("interfaces", Holder::Pane, || interfaces_of(4), 5, 20),
            ("timeline", Holder::Pane, || timeline_of(2), 5, 20),
            ("config", Holder::Pane, config_tab, 3, 13),
            ("device log", Holder::Pane, || device_log_of(2), 7, 22),
            (
                "terminal",
                Holder::Pane,
                || {
                    let mut model = lab_devices_model();
                    open_tab(&mut model, Tab::Terminal);
                    model
                },
                7,
                22,
            ),
            ("device list", Holder::Devices, devices_bench, 5, 16),
            ("alerts box", Holder::Devices, || alerts_of(2), 2, 6),
            (
                "scenarios",
                Holder::Sonda(view::Part::Scenarios),
                || sonda_of(1),
                2,
                17,
            ),
            (
                "details",
                Holder::Sonda(view::Part::Details),
                || tabbed(sonda_of(1), 1),
                3,
                18,
            ),
            (
                "run pane",
                Holder::Run,
                || {
                    let mut model = answered(&numbered(40));
                    focus_run(&mut model, 60, 15);
                    model
                },
                10,
                25,
            ),
            (
                "alerts view",
                Holder::Alerts,
                || on_view(Tab::Alerts),
                4,
                13,
            ),
            (
                "alerts view with a selected alert",
                Holder::Alerts,
                || moved(alerts_of(20), '3', 1),
                4,
                13,
            ),
            ("logs view", Holder::Alerts, || on_view(Tab::Logs), 7, 19),
            (
                "metrics view",
                Holder::Alerts,
                || on_view(Tab::Metrics),
                7,
                11,
            ),
        ];
        for (label, box_holder, build, small, large) in boxes {
            for (width, height, rows) in [(60, 15, small), (100, 30, large)] {
                let model = build();

                assert_eq!(holder(&model), box_holder, "{label}");
                assert_eq!(
                    shown_rows(&model, Rect::new(0, 0, width, height)),
                    rows,
                    "{label} {width}x{height}"
                );
            }
        }
    }

    fn rich(pane: Option<bool>) -> Model {
        let dir = fixture("book-lab");
        let located = locate(&dir, Some(&dir)).unwrap();
        let mut first = stacks(Some(&located), Vec::new()).unwrap().remove(0);
        first.env = (first.env.clone().into_iter())
            .chain([(
                "SONDA_SERVER_URL".to_string(),
                "http://localhost:8085".to_string(),
            )])
            .collect();
        let chapters = (1..=12)
            .map(|index| Stack {
                name: format!("ch{index}"),
                ..first.clone()
            })
            .collect();
        let mut model = Model::new(Start {
            nodes: located.nodes(),
            topology: Some(located.topology()),
            lab: Some(located),
            home: Workbench::Devices,
            chooser: pane.is_none(),
            ..start(chapters)
        });
        let template = devices_model(environment_located("infrahub")).devices()[0].clone();
        let devices = (1..=40)
            .map(|index| {
                let mut device = template.clone();
                device.name = format!("d{index:02}");
                device.interfaces = vec![template.interfaces[0].clone(); 30];
                device.sessions = vec![template.sessions[0].clone(); 12];
                device
            })
            .collect();
        let alerts = (0..20)
            .map(|index| alert("d01", &format!("a{index:02}"), "2026-11-09T13:53:32Z"))
            .collect();
        let text: Vec<String> = (1..=12).map(|index| format!("text {index:02}")).collect();
        let lines = std::iter::once(log_line(41, &text.join("\n")))
            .chain((1..=40).map(|index| log_line(index, &format!("line {index:02}"))))
            .collect();
        let nodes = (1..=30)
            .map(|index| NodeRow {
                name: format!("n{index:02}"),
                kind: "nokia_srlinux".to_string(),
                state: Some("running".to_string()),
            })
            .collect();
        model.apply(every_service_up(0));
        model.apply(Update::Devices(Ok(devices)));
        let samples = peer_samples(1.0)
            .into_iter()
            .map(|mut sample| {
                sample
                    .labels
                    .insert("device".to_string(), "d01".to_string());
                sample
            })
            .collect();
        model.apply(Update::Metrics(Ok(samples)));
        model.apply(Update::Alerts(Ok(alerts)));
        model.apply(Update::DeviceLogs("d01".to_string(), Ok(lines)));
        model.apply(Update::Nodes(Ok(nodes)));
        model.apply(Update::Logs(
            0,
            "loki".to_string(),
            Err(LONG_ERROR.to_string()),
        ));
        let Some(pane) = pane else {
            return model;
        };
        model.apply(Update::Sonda(data::Update {
            at: Instant::now(),
            list: Ok(scenarios(20)),
            selected: None,
        }));
        "sx".chars().for_each(|typed| press(&mut model, typed));
        handle(
            &mut model,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        for line in numbered(40) {
            model.apply(Update::ActionLine(line));
        }
        model.apply(Update::ActionEnded(End::Exited(0)));
        model.apply(lab_lines("d01", 40));
        if !pane {
            press(&mut model, 'o');
        }
        model
    }

    fn lab_lines(device: &str, count: i64) -> Update {
        Update::LabLogs(Ok((1..=count)
            .map(|index| {
                (
                    [("device".to_string(), device.to_string())].into(),
                    log_line(index, &format!("lab {index:02}")),
                )
            })
            .collect()))
    }

    fn lab_logs_of(count: i64) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(lab_lines("srl1", count));
        press(&mut model, '3');
        press(&mut model, ']');
        model
    }

    fn looped(model: &mut Model, area: Rect) {
        crate::measure(model, area);
    }

    fn long_details() -> Model {
        let fields: Vec<String> = (1..=30)
            .map(|index| format!(r#""f{index:02}":1"#))
            .collect();
        let show = format!("{{{}}}", fields.join(","));
        tabbed(sonda_details(r#"{"state":"running"}"#, &show), 1)
    }

    fn services_box() -> Model {
        let mut model = opened("a");
        let rows = vec![row("grafana", "running"), row("loki", "running")];
        model.apply(listing(0, Ok(rows)));
        tabbed(model, 1)
    }

    fn config_tab() -> Model {
        let mut model = lab_devices_model();
        press(&mut model, 'g');
        for line in numbered(60) {
            model.apply(Update::ActionLine(line));
        }
        model.apply(Update::ActionEnded(End::Exited(0)));
        open_tab(&mut model, Tab::Config);
        focus_tabs(&mut model);
        model
    }

    #[test]
    fn after_a_g_with_no_difference_the_second_header_line_says_none_missing() {
        let mut model = lab_devices_model();
        model.apply(Update::Intended(vec![(
            "nobs-t-srl1".to_string(),
            Ok("set / a b on\n".to_string()),
            Some(Syntax::SrLinux),
        )]));
        press(&mut model, 'g');
        model.apply(Update::ActionLine("set / a b on".to_string()));
        model.apply(Update::ActionEnded(End::Exited(0)));
        open_tab(&mut model, Tab::Config);
        focus_tabs(&mut model);

        let screen = drawn(&mut model, 100, 30);

        assert!(row_with(&screen, "│ fetched ").contains("  none missing "));
    }

    #[test]
    fn the_intended_view_gives_the_page_keys_the_rows_under_its_two_header_lines() {
        let area = Rect::new(0, 0, 60, 15);
        let mut model = lab_devices_model();
        model.apply(Update::Intended(vec![(
            "nobs-t-srl1".to_string(),
            Ok(numbered(40).join("\n")),
            Some(Syntax::SrLinux),
        )]));
        open_tab(&mut model, Tab::Config);
        focus_tabs(&mut model);
        looped(&mut model, area);

        let screen = drawn(&mut model, 60, 15);
        let listed = screen.iter().filter(|row| row.contains("│  line ")).count();
        assert!(screen
            .iter()
            .any(|row| row.contains("│ press g to compare with the device")));
        assert_eq!(shown_rows(&model, area), listed);

        handle(
            &mut model,
            KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE),
        );
        assert_eq!(model.intended_view().unwrap().scroll, listed - 1);
    }

    #[test]
    fn wherever_j_moves_a_page_key_moves_as_j_pressed_page_times() {
        let area = Rect::new(0, 0, 60, 15);
        let pressed = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let row = |typed| pressed(KeyCode::Char(typed));
        let reach = |(build, path): &(Build, Vec<KeyEvent>), moves: &[KeyEvent]| {
            let mut model = build();
            for key in path {
                looped(&mut model, area);
                handle(&mut model, *key);
            }
            looped(&mut model, area);
            moves.iter().for_each(|key| drop(handle(&mut model, *key)));
            looped(&mut model, area);
            model
        };
        let bare: Build = || rich(None);
        let mut states = vec![
            (bare, vec![]),
            (bare, vec![row('?')]),
            (long_details, vec![]),
            (services_box, vec![]),
            (|| stacks_of(20), vec![]),
            (|| services_log_of(forty_lines()), vec![]),
            (config_tab, vec![]),
            (|| sonda_of(10), vec![]),
            (boxed_entry, vec![]),
        ];
        let panes: [Build; 2] = [|| rich(Some(false)), || rich(Some(true))];
        for pane in panes {
            for digit in ['1', '2', '3', '4'] {
                for tabs in 0..4 {
                    for turns in 0..7 {
                        for enter in [false, true] {
                            for help in [false, true] {
                                let mut path = vec![row(digit)];
                                let inward = if digit == '3' {
                                    KeyCode::Tab
                                } else {
                                    KeyCode::Enter
                                };
                                path.extend(std::iter::repeat_n(pressed(inward), tabs));
                                path.extend(std::iter::repeat_n(row(']'), turns));
                                path.extend(enter.then(|| pressed(KeyCode::Enter)));
                                if help {
                                    path.extend([row('?'), row('?')]);
                                }
                                states.push((pane, path));
                            }
                        }
                    }
                }
            }
        }
        let place_of = |model: &Model| {
            let (bench, tab) = (model.workbench(), model.tab());
            let following = match (bench, tab) {
                (Workbench::Services, Tab::Logs) => model.logs().map(|logs| logs.2),
                (Workbench::Devices, Tab::Logs) => model.device_logs().map(|logs| logs.2),
                (Workbench::Observability, Tab::Logs) => Some(model.lab_logs().1),
                _ => None,
            };
            let state = match following {
                Some(true) => " following",
                Some(false) => " paused",
                None => "",
            };
            match holder(model) {
                Holder::Pane | Holder::Alerts => format!("{bench:?} {tab:?}{state}"),
                other => format!("{other:?}"),
            }
        };
        let bottom = vec![row('j'); 80];
        let top: Vec<KeyEvent> = bottom.iter().copied().chain(vec![row('k'); 80]).collect();
        let mut frames = Vec::new();
        let mut compared = Vec::new();
        for state in states {
            let quiet = |keys: &[KeyEvent]| {
                let mut model = reach(&state, keys);
                model.clear_notice();
                drawn_buffer(&mut model, 60, 15)
            };
            let base = quiet(&[]);
            let moves = |typed| quiet(&[row(typed)]) != base;
            if frames.contains(&base) || !(moves('j') || moves('k')) {
                continue;
            }
            frames.push(base);
            for edge in [&[][..], &bottom, &top] {
                for (page, typed) in [(KeyCode::PageDown, 'j'), (KeyCode::PageUp, 'k')] {
                    let mut paged = reach(&state, edge);
                    let place = place_of(&paged);
                    handle(&mut paged, pressed(page));
                    let mut rowed = reach(&state, edge);
                    let presses = vec![row(typed); rowed.page()];
                    presses
                        .iter()
                        .for_each(|key| drop(handle(&mut rowed, *key)));
                    paged.clear_notice();
                    rowed.clear_notice();
                    assert_eq!(
                        drawn(&mut paged, 60, 15),
                        drawn(&mut rowed, 60, 15),
                        "{place} {:?} {} {page:?}",
                        state.1,
                        edge.len()
                    );
                    compared.push(place);
                }
            }
        }
        compared.sort();
        compared.dedup();
        assert_eq!(
            compared,
            [
                "Chapters",
                "Chooser",
                "Devices",
                "Devices Config",
                "Devices Interfaces",
                "Devices Logs following",
                "Devices Logs paused",
                "Devices Overview",
                "Devices Timeline",
                "Entry",
                "Keys",
                "Nodes",
                "Observability Alerts",
                "Observability Logs following",
                "Observability Logs paused",
                "Observability Metrics",
                "Overview",
                "Run",
                "Services",
                "Services Logs following",
                "Services Logs paused",
                "Services Overview",
                "Sonda(Details)",
                "Sonda(Scenarios)"
            ]
        );
    }

    #[test]
    fn a_move_away_from_the_newest_line_pauses_a_following_log_and_moves() {
        type Seen = fn(&Model) -> (bool, usize);
        type Follow = fn(bool) -> Vec<Command>;
        type OfLines = fn(i64) -> Model;
        let area = Rect::new(0, 0, 100, 30);
        let pressed = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let frame = |model: &mut Model| drawn(model, 100, 30).join("\n");
        let logs: [(OfLines, char, Seen, Follow, &str); 4] = [
            (
                |count| services_log_of((0..count).map(|index| format!("l{index}")).collect()),
                'k',
                |model| model.logs().map(|logs| (logs.2, logs.3)).unwrap(),
                |on| vec![Command::Follow(on)],
                "paused",
            ),
            (
                device_log_of,
                'j',
                |model| model.device_logs().map(|logs| (logs.2, logs.3)).unwrap(),
                |on| vec![Command::FollowDevice(on)],
                "paused",
            ),
            (
                lab_logs_of,
                'j',
                |model| (model.lab_logs().1, model.lab_logs().2.unwrap_or(0)),
                |_| Vec::new(),
                "paused",
            ),
            (
                |count| {
                    let mut model = answered(&numbered(count as usize));
                    focus_run(&mut model, 100, 30);
                    model
                },
                'k',
                |model| {
                    let back = model.run_overflow() - model.run_scroll();
                    (back == 0, back)
                },
                |_| Vec::new(),
                "f follow",
            ),
        ];
        for (index, (build, away, seen, follow, word)) in logs.into_iter().enumerate() {
            let (toward, away_page, toward_page) = match away {
                'k' => ('j', KeyCode::PageUp, KeyCode::PageDown),
                _ => ('k', KeyCode::PageDown, KeyCode::PageUp),
            };
            for (key, paged) in [(KeyCode::Char(away), false), (away_page, true)] {
                let mut model = build(100);
                looped(&mut model, area);
                assert_eq!(seen(&model), (true, 0), "{index} {key:?}");
                let rows = if paged { model.page() } else { 1 };
                assert!(!paged || rows > 1, "{index}");

                let commands = handle(&mut model, pressed(key));
                assert_eq!(commands, follow(false), "{index} {key:?}");
                looped(&mut model, area);
                assert_eq!(seen(&model), (false, rows), "{index} {key:?}");
                assert!(frame(&mut model).contains(word), "{index} {key:?}");

                let commands = handle(&mut model, pressed(KeyCode::Char('f')));
                assert_eq!(commands, follow(true), "{index} {key:?} f");
                looped(&mut model, area);
                assert_eq!(seen(&model), (true, 0), "{index} {key:?} f");
                assert!(!frame(&mut model).contains(word), "{index} {key:?} f");
            }
            for key in [KeyCode::Char(toward), toward_page] {
                let mut model = build(100);
                looped(&mut model, area);
                let before = frame(&mut model);

                assert_eq!(handle(&mut model, pressed(key)), [], "{index} {key:?}");
                looped(&mut model, area);
                assert_eq!(seen(&model), (true, 0), "{index} {key:?}");
                let after = frame(&mut model);
                let above = |frame: &str| -> Vec<String> {
                    frame.lines().rev().skip(1).map(String::from).collect()
                };
                assert_eq!(above(&after), above(&before), "{index} {key:?}");
                assert!(model.notice().is_some(), "{index} {key:?}");
            }
            if word == "paused" {
                for key in [KeyCode::Char(away), away_page] {
                    let mut model = build(1);
                    looped(&mut model, area);

                    let commands = handle(&mut model, pressed(key));
                    assert_eq!(commands, [], "{index} one line {key:?}");
                    assert_eq!(seen(&model), (true, 0), "{index} one line {key:?}");
                }
            }
        }
    }

    fn log_line(seconds: i64, text: &str) -> nobs_core::loki::Line {
        nobs_core::loki::Line {
            nanoseconds: seconds * 1_000_000_000,
            text: text.to_string(),
        }
    }

    fn boxed_entry() -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        let text: Vec<String> = (1..=12).map(|index| format!("text {index:02}")).collect();
        model.apply(Update::DeviceLogs(
            "srl1".to_string(),
            Ok(vec![
                log_line(2, &text.join("\n")),
                log_line(1, "older entry"),
            ]),
        ));
        open_tab(&mut model, Tab::Timeline);
        focus_tabs(&mut model);
        handle(
            &mut model,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        model
    }

    fn box_title(rows: &[String]) -> String {
        let row = rows.iter().find(|row| row.contains("╭ log")).unwrap();
        row.chars().skip(usize::from(LEFT_NARROW)).collect()
    }

    #[test]
    fn the_box_of_an_entry_moves_its_text_by_one_line_and_says_how_many_lines_are_hidden() {
        let mut model = boxed_entry();
        let title = box_title(&drawn(&mut model, 60, 15));
        let turn = |model: &mut Model, key: char, times: usize| {
            for _ in 0..times {
                press(model, key);
            }
            let rows = drawn(model, 60, 15);
            model.set_popup_overflow(popup_overflow(model, Rect::new(0, 0, 60, 15)));
            let screen = rows.join("\n");
            assert_eq!(box_title(&rows), title, "{screen}");
            assert_eq!(model.timeline_row(), 0, "{screen}");
            let right: Vec<String> = rows
                .iter()
                .map(|row| row.chars().skip(usize::from(LEFT_NARROW)).collect())
                .collect();
            assert!(right.iter().all(|row| !row.contains('>')), "{screen}");
            screen
        };
        let steps = [
            ('j', 0, "↓9", "text 01", "text 12"),
            ('j', 1, "↑1 ↓8", "text 02", "text 01"),
            ('j', 20, "↑9", "text 12", "text 08"),
            ('k', 1, "↑8 ↓1", "text 09", "text 12"),
        ];
        for (key, times, mark, shown, hidden) in steps {
            let screen = turn(&mut model, key, times);

            let edge = format!("─ {mark} ─╯  ");
            assert!(screen.contains(&edge), "{key} {times}: {edge}\n{screen}");
            assert!(screen.contains(shown), "{key} {times}: {shown}\n{screen}");
            assert!(
                !screen.contains(hidden),
                "{key} {times}: {hidden}\n{screen}"
            );
        }
    }

    fn services_log_of(texts: Vec<String>) -> Model {
        let mut model = opened("a");
        model.apply(listing(0, Ok(vec![row("grafana", "running")])));
        press(&mut model, 'l');
        press(&mut model, 'l');
        let lines = texts
            .iter()
            .map(|text| format!("2026-11-09T13:53:32Z {text}"))
            .collect();
        model.apply(Update::Logs(0, "grafana".to_string(), Ok(lines)));
        model
    }

    fn device_log_of(count: i64) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        let lines = (0..count)
            .map(|index| log_line(index, &format!("line {index:02}")))
            .collect();
        model.apply(Update::DeviceLogs("srl1".to_string(), Ok(lines)));
        open_tab(&mut model, Tab::Logs);
        focus_tabs(&mut model);
        model
    }

    fn forty_lines() -> Vec<String> {
        (0..40).map(|index| format!("line {index:02}")).collect()
    }

    fn log_marked(model: &mut Model, mark: &str) -> String {
        let rows = drawn(model, 60, 15);
        let screen = rows.join("\n");
        let edge = format!("─ {mark} ─╯");
        assert!(
            rows.iter().any(|row| row.ends_with(&edge)),
            "{edge}\n{screen}"
        );
        screen
    }

    #[test]
    fn the_service_log_pane_counts_the_lines_above_and_below() {
        let mut model = services_log_of(forty_lines());
        log_marked(&mut model, "↑33");
        press(&mut model, 'f');

        for (times, mark) in [(3, "↑30 ↓3"), (36, "↓39")] {
            model = moved(model, 'k', times);
            log_marked(&mut model, mark);
        }
    }

    #[test]
    fn the_device_log_pane_counts_the_lines_above_and_below() {
        let mut model = device_log_of(40);
        log_marked(&mut model, "↓33");
        press(&mut model, 'f');

        for (times, mark) in [(3, "↑3 ↓30"), (36, "↑39")] {
            model = moved(model, 'j', times);
            log_marked(&mut model, mark);
        }
    }

    #[test]
    fn in_the_paused_device_log_j_shows_the_older_lines_below_and_k_the_newer_above() {
        for (down, up) in [
            (KeyCode::Char('j'), KeyCode::Char('k')),
            (KeyCode::Down, KeyCode::Up),
        ] {
            let mut model = device_log_of(40);
            press(&mut model, 'f');

            handle(&mut model, KeyEvent::new(down, KeyModifiers::NONE));
            let screen = log_marked(&mut model, "↑1 ↓32");
            assert!(!screen.contains("line 39"), "{down:?}\n{screen}");
            assert!(screen.contains("line 38"), "{down:?}\n{screen}");

            handle(&mut model, KeyEvent::new(up, KeyModifiers::NONE));
            let screen = log_marked(&mut model, "↓33");
            assert!(screen.contains("line 39"), "{up:?}\n{screen}");
        }
    }

    #[test]
    fn a_service_log_line_wider_than_the_pane_ends_with_an_ellipsis() {
        let mut model = services_log_of(vec!["word ".repeat(30)]);

        let rows = drawn(&mut model, 60, 15);

        let row = row_with(&rows, "word word");
        assert!(row.ends_with("…│"), "{}", rows.join("\n"));
    }

    #[test]
    fn the_open_box_keeps_the_entry_that_was_opened_when_newer_entries_arrive() {
        let mut model = boxed_entry();
        let before = drawn(&mut model, 60, 15);

        model.apply(Update::DeviceLogs(
            "srl1".to_string(),
            Ok(vec![log_line(3, "newest entry")]),
        ));
        let after = drawn(&mut model, 60, 15);

        let screen = after.join("\n");
        assert_eq!(model.timeline()[1].text.lines().next(), Some("text 01"));
        assert_eq!(box_title(&after), box_title(&before), "{screen}");
        assert!(screen.contains("text 01"), "{screen}");
        assert!(!screen.contains("newest entry"), "{screen}");
    }

    type Step = fn(&mut Model);

    fn timeline_exits() -> [(&'static str, Build, Step); 9] {
        let from_the_service: Build = || from_the_source_service(boxed_entry());
        [
            ("next tab", boxed_entry, |model| press(model, ']')),
            ("digit", boxed_entry, |model| press(model, '2')),
            ("terminal", lab_popup, |model| {
                press(model, 't');
                assert_eq!(model.tab(), Tab::Terminal);
            }),
            ("config fetch", lab_popup, |model| {
                press(model, 'g');
                assert_eq!(model.tab(), Tab::Config);
            }),
            ("run pane", boxed_entry, |model| {
                press(model, 'o');
                assert_eq!(model.focus(), Focus::Run);
            }),
            ("chooser and back", boxed_entry, |model| {
                press(model, 'e');
                assert!(model.chooser());
                code(model, KeyCode::Esc);
                assert!(!model.chooser());
            }),
            ("source down", from_the_service, |model| {
                let names: Vec<&str> = SERVICES.iter().map(|row| row.compose).collect();
                let rows = names.iter().map(|name| row(name, "exited")).collect();
                model.apply(Update::Services(0, defined(&names), Ok(rows)));
                let note = model.device_note();
                assert_eq!(note.as_deref(), Some("the environment is down"));
            }),
            ("source forgotten", from_the_service, |model| {
                model.apply(listing(0, Ok(vec![row("grafana", "running")])));
                let note = model.device_note();
                assert_eq!(note.as_deref(), Some("no sot in this environment"));
            }),
            ("another device at the index", boxed_entry, |model| {
                let mut list = model.devices().to_vec();
                list.reverse();
                model.apply(Update::Devices(Ok(list)));
                assert_eq!(model.selected_device().unwrap().name, "srl2");
            }),
        ]
    }

    #[test]
    fn esc_after_each_exit_of_the_timeline_does_something_visible() {
        for (width, height) in [(60, 15), (100, 30)] {
            for (exit, build, leave) in timeline_exits() {
                let mut model = build();
                settled(&mut model, width, height);
                leave(&mut model);
                if model.in_session() {
                    let leave_session = KeyEvent::new(KeyCode::Char(']'), KeyModifiers::CONTROL);
                    handle(&mut model, leave_session);
                }
                let row = usize::from(width);
                let panes = 2 * row..row * usize::from(height - 1);
                let mut before = settled_buffer(&mut model, width, height);
                loop {
                    code(&mut model, KeyCode::Esc);
                    if model.notice() == Some("already at the top") {
                        break;
                    }
                    let after = settled_buffer(&mut model, width, height);
                    let screen = rows_of(&after).join("\n");
                    let same = after.content()[panes.clone()] == before.content()[panes.clone()];
                    assert!(!same, "{exit}\n{screen}");
                    before = after;
                }
            }
        }
    }

    #[test]
    fn leaving_the_timeline_closes_its_entry_box() {
        let still_open: Vec<&str> = timeline_exits()
            .into_iter()
            .filter(|(exit, build, leave)| {
                let mut model = build();
                assert!(model.popup(), "{exit}");
                leave(&mut model);
                model.popup()
            })
            .map(|(exit, ..)| exit)
            .collect();
        assert_eq!(still_open, [""; 0]);

        let same_devices = |model: &mut Model| {
            let list = model.devices().to_vec();
            model.apply(Update::Devices(Ok(list)));
        };
        for resized in [(100, 30), (40, 10)] {
            let mut model = boxed_entry();
            let before = settled(&mut model, 60, 15);
            settled(&mut model, resized.0, resized.1);
            same_devices(&mut model);
            assert!(model.popup(), "{resized:?}");
            assert_eq!(settled(&mut model, 60, 15), before, "{resized:?}");
        }
        for (layer, opening) in [("help", '?'), ("menu", 'a')] {
            let mut model = boxed_entry();
            let before = settled(&mut model, 60, 15);
            press(&mut model, opening);
            assert!(model.help() || model.menu().is_some(), "{layer}");
            same_devices(&mut model);
            assert!(model.popup(), "{layer}");
            code(&mut model, KeyCode::Esc);
            assert_eq!(settled(&mut model, 60, 15), before, "{layer}");
        }
        let mut model = boxed_entry();
        press(&mut model, 'm');
        press(&mut model, 'y');
        assert!(model.run_pane());
        assert_eq!(model.focus(), Focus::Tabs);
        assert!(model.popup());
    }

    #[test]
    fn while_an_entry_box_is_open_the_run_pane_and_the_run_line_do_not_say_esc_fold() {
        let pane: Build = || moved(moved(boxed_entry(), 'm', 1), 'y', 1);
        let line: Build = || with_an_error_and_the_run_pane(boxed_entry());
        for (build, start) in [(pane, "╭ run  "), (line, " run  ")] {
            let mut model = build();
            let rows = settled(&mut model, 60, 15);
            let run = row_with(&rows, " run  ");
            assert!((model.popup(), model.run_pane()) == (true, true), "{run}");
            assert!(run.starts_with(start), "{run}");
            assert!(!run.contains("Esc fold"), "{run}");

            code(&mut model, KeyCode::Esc);

            let rows = settled(&mut model, 60, 15);
            let run = row_with(&rows, " run  ");
            assert!((model.popup(), model.run_pane()) == (false, true), "{run}");
            assert!(run.contains("Esc fold"), "{run}");
        }
    }

    #[test]
    fn while_a_question_or_the_flap_form_is_open_the_run_pane_and_the_run_line_do_not_say_esc_fold()
    {
        let services: Build = || {
            let mut model = services_bench();
            open_tab(&mut model, Tab::Sonda);
            model
        };
        let (pane, line) = ("╭ run  ", " run  ");
        let cases = [
            ("question", services, "X", line),
            ("simulator load", sonda_that_asks, LOAD_KEYS, line),
            ("simulator delete", sonda_that_asks, "d", line),
            ("flap form", flappable, "F", pane),
        ];
        for (name, build, keys, narrow) in cases {
            for (width, height, start) in [(100, 30, pane), (60, 15, narrow)] {
                let mut model = with_an_error_and_the_run_pane(build());
                let run = |model: &mut Model| {
                    let rows = settled(model, width, height);
                    let run = row_with(&rows, " run  ").to_string();
                    assert!(run.starts_with(start), "{name}: {run}");
                    run
                };
                let before = run(&mut model);
                assert!(before.contains("Esc fold"), "{name}: {before}");

                press_all(&mut model, keys);

                assert!(open_box(&model).is_some(), "{name}");
                let open = run(&mut model);
                assert!(!open.contains("Esc fold"), "{name}: {open}");

                code(&mut model, KeyCode::Esc);

                assert!(open_box(&model).is_none(), "{name}");
                assert_eq!(run(&mut model), before, "{name}");
            }
        }
    }

    #[test]
    fn the_key_line_of_a_device_overview_names_the_window_and_not_the_brackets() {
        for build in [devices_bench as Build, lab_devices_model] {
            let mut model = build();
            focus_tabs(&mut model);
            assert_eq!(Place::of(&model), Place::DeviceOverview);

            let line = key_line(&model, 100).concat();
            assert!(line.contains("  - + window  "), "{line}");
            for width in [60, 100] {
                let line = key_line(&model, width).concat();
                assert!(!line.contains("[ ] tab"), "{line}");
            }

            press(&mut model, '?');
            let screen = settled(&mut model, 60, 15).join("\n");
            assert!(screen.contains("  - + window"), "{screen}");
        }
    }

    #[test]
    fn the_key_line_and_the_help_name_tab_and_j_k_for_each_lab_focus_and_the_device_tabs() {
        let lab_line = " Tab focus  j/k move  D deploy  X destroy  a actions  ? help";
        assert_eq!(key_line(&lab_bench(2), 100), [lab_line], "chapters");
        let lab = nodes_of(2);
        assert_eq!(lab.focus(), Focus::Tabs);
        assert_eq!(key_line(&lab, 100), [lab_line], "nodes");

        for (tab, start) in [
            (Tab::Overview, " Tab next tab  Esc back  - + window  "),
            (
                Tab::Interfaces,
                " Tab next tab  Esc back  j/k move  F flap  ",
            ),
            (
                Tab::Timeline,
                " Enter full text  [ ] tab  Esc back  - + window  ",
            ),
            (Tab::Logs, " [ ] tab  Esc back to list  f pause  / filter  "),
        ] {
            let mut model = devices_bench();
            open_tab(&mut model, tab);
            focus_tabs(&mut model);
            let line = key_line(&model, 100).concat();
            assert!(line.starts_with(start), "{tab:?}: {line}");
        }
        let mut boxed = boxed_entry();
        looped(&mut boxed, Rect::new(0, 0, 60, 15));
        let line = key_line(&boxed, 60).concat();
        assert!(line.starts_with(" Esc close  j/k move"), "{line}");

        let entries = help_entries(&lab_bench(1));
        assert_eq!(entries[1], ("e".to_string(), "environments"));
        assert_eq!(entries[2], ("Tab".to_string(), "focus next pane"));
        assert!(entries.contains(&("Esc".to_string(), "close/fold/back")));
        assert!(keymap::help_table(Workbench::Lab).iter().all(|row| row
            .hint
            .entry()
            .1
            .chars()
            .count()
            <= 17));
    }

    #[test]
    fn a_list_longer_than_its_pane_draws_a_scrollbar_where_its_rows_are() {
        type Steps = &'static [(usize, &'static str, &'static str)];
        let cases: [(&str, Build, char, &str, Steps); 10] = [
            (
                "services list",
                || stacks_of(20),
                'j',
                "╯",
                &[
                    (0, "↓12", "▌ ○ s01"),
                    (10, "↑3 ↓9", "▌ ○ s11"),
                    (19, "↑12", "▌ ○ s20"),
                ],
            ),
            (
                "chapters",
                || lab_bench(10),
                'k',
                "╯",
                &[
                    (0, "↑5", "▌ ch10"),
                    (3, "↑2 ↓3", "▌ ch7"),
                    (9, "↓5", "▌ ch1 "),
                ],
            ),
            (
                "services",
                || services_of(22),
                'j',
                "╯",
                &[(0, "↓14", "s01"), (10, "↑3 ↓11", "s11"), (21, "↑14", "s22")],
            ),
            (
                "devices",
                || devices_of(30),
                'j',
                "┤",
                &[(0, "↓25", "d01"), (10, "↑6 ↓19", "d11"), (29, "↑25", "d30")],
            ),
            (
                "alerts",
                || alerts_of(10),
                'j',
                "╯",
                &[(0, "↓8", "a00"), (5, "↑4 ↓4", "a05"), (9, "↑8", "a09")],
            ),
            (
                "timeline",
                || timeline_of(20),
                'j',
                "╯",
                &[(0, "↓13", "▌"), (10, "↑4 ↓9", "▌"), (19, "↑13", "▌")],
            ),
            (
                "sonda",
                || sonda_of(10),
                'j',
                "╯",
                &[(0, "↓7", "n00"), (5, "↑3 ↓4", "n05"), (9, "↑7", "n09")],
            ),
            (
                "nodes",
                || nodes_of(10),
                'j',
                "╯",
                &[
                    (0, "↓5", "▌ n01"),
                    (5, "↑1 ↓4", "▌ n06"),
                    (9, "↑5", "▌ n10"),
                ],
            ),
            (
                "interfaces",
                || interfaces_of(20),
                'j',
                "╯",
                &[
                    (0, "↓14", "▌ e01"),
                    (10, "↑5 ↓9", "▌ e11"),
                    (19, "↑14", "▌ e20"),
                ],
            ),
            (
                "chooser",
                || Model::new(start(many_stacks(20))),
                'j',
                "╯",
                &[
                    (0, "↓10", "▌ s01"),
                    (10, "↑1 ↓9", "▌ s11"),
                    (19, "↑10", "▌ s20"),
                ],
            ),
        ];
        for (label, build, key, corner, steps) in cases {
            let mut thumbs = Vec::new();
            for &(times, mark, shown) in steps {
                let mut model = moved(build(), key, times);
                let rows = drawn(&mut model, 60, 15);
                let screen = rows.join("\n");
                if corner == "┤" {
                    let edge = format!(" {mark} ─┤");
                    assert!(screen.contains(&edge), "{label} {times}: {edge}\n{screen}");
                }
                let thumb: Vec<usize> = (0..rows.len())
                    .filter(|&y| rows[y].ends_with("█") || rows[y].contains("█│"))
                    .collect();

                assert!(!thumb.is_empty(), "{label} {times}: no scrollbar\n{screen}");
                assert!(screen.contains(shown), "{label} {times}: {shown}\n{screen}");
                thumbs.push((mark, thumb[0], thumb[thumb.len() - 1]));
            }
            let top = thumbs.iter().map(|thumb| thumb.1).min();
            let end = thumbs.iter().map(|thumb| thumb.2).max();
            let (before, after) = (thumbs[0], thumbs[thumbs.len() - 1]);
            assert_ne!((before.1, before.2), (after.1, after.2), "{label}");
            for (mark, first, last) in thumbs {
                if !mark.contains('↑') {
                    assert_eq!(Some(first), top, "{label} {mark}");
                }
                if !mark.contains('↓') {
                    assert_eq!(Some(last), end, "{label} {mark}");
                }
            }
        }
    }

    #[test]
    fn j_on_the_lab_overview_draws_the_hidden_line_and_marks_the_lines_above() {
        let mut model = long_lines_pane();

        let before = drawn_buffer(&mut model, 60, 15);
        model.set_lab_overflow(lab_overflow(&model, Rect::new(0, 0, 60, 15)));
        press(&mut model, 'j');
        let after = drawn_buffer(&mut model, 60, 15);

        let screens = [rows_of(&before).join("\n"), rows_of(&after).join("\n")];
        assert!(screens[0].contains(" ps ch1: exit 1"), "{}", screens[0]);
        assert!(!screens[0].contains("│ ● nobs-t-srl1"), "{}", screens[0]);
        assert!(bottom(&before).ends_with("─ ↓3 ─╯"), "{}", screens[0]);
        assert!(screens[1].contains("│ ● nobs-t-srl1"), "{}", screens[1]);
        assert!(bottom(&after).ends_with("─ ↑1 ↓2 ─╯"), "{}", screens[1]);
    }

    #[test]
    fn the_answer_of_s_stands_in_the_run_pane_with_its_exit_status() {
        let answers: [(&str, &[&str], &[&str], i32); 2] = [
            (
                "show version",
                &[
                    "Hostname             : srl1",
                    "OS                   : SR Linux",
                ],
                &[],
                0,
            ),
            (
                "show nonsense words",
                &[],
                &["Parsing error: Unknown token 'nonsense'. Options are [...]"],
                1,
            ),
        ];
        for (command, out, error, code) in answers {
            let mut model = lab_devices_model();
            press(&mut model, 's');
            command.chars().for_each(|typed| press(&mut model, typed));
            handle(
                &mut model,
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            );
            for line in out {
                model.apply(Update::ActionLine(line.to_string()));
            }
            for line in error {
                model.apply(Update::ActionError(line.to_string()));
            }
            model.apply(Update::ActionEnded(End::Exited(code)));

            let screen = drawn(&mut model, 100, 30).join("\n").replace(NO_BREAK, " ");

            let title = format!(" run  device run nobs-t-srl1 {command}  exit {code}");
            assert!(screen.contains(&title), "{title}\n{screen}");
            for line in out.iter().chain(error) {
                assert!(screen.contains(line), "{line}\n{screen}");
            }
        }
    }

    fn focused_box(buffer: &Buffer) -> Option<Rect> {
        let (left, top) = *focused_cells(buffer, "╭").first()?;
        let (right, _) = focused_cells(buffer, "╮")
            .into_iter()
            .find(|&(x, y)| y == top && x > left)?;
        let (_, end) = focused_cells(buffer, "╰")
            .into_iter()
            .find(|&(x, y)| x == left && y > top)?;
        Some(Rect::new(left, top, right - left + 1, end - top + 1))
    }

    fn bottom(buffer: &Buffer) -> String {
        focused_box(buffer).map_or_else(String::new, |area| {
            rows_of(buffer)[usize::from(area.bottom() - 1)].clone()
        })
    }

    fn sonda_details(stats: &str, show: &str) -> Model {
        let mut model = sonda_of(1);
        model.apply(Update::Sonda(data::Update {
            at: Instant::now(),
            list: Ok(scenarios(1)),
            selected: Some((
                "id00".to_string(),
                Ok(show.to_string()),
                Ok(stats.to_string()),
            )),
        }));
        model
    }

    fn details_rows(buffer: &Buffer) -> Vec<String> {
        let Some(area) = focused_box(buffer) else {
            return Vec::new();
        };
        (area.top() + 1..area.bottom() - 1)
            .map(|y| {
                let row: String = (area.left() + 1..area.right() - 1)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect();
                row.trim_end().to_string()
            })
            .collect()
    }

    #[test]
    fn j_on_the_sonda_details_draws_the_hidden_line_and_marks_the_lines_above() {
        let mut model = sonda_details(r#"{"state":"running"}"#, r#"{"name":"cpu"}"#);
        focus_tabs(&mut model);

        let before = drawn_buffer(&mut model, 60, 15);
        model.set_details_overflow(sonda_overflow(&model, Rect::new(0, 0, 60, 15)));
        press(&mut model, 'j');
        let after = drawn_buffer(&mut model, 60, 15);

        let screens = [rows_of(&before).join("\n"), rows_of(&after).join("\n")];
        assert_eq!(
            details_rows(&before),
            ["plays a", "scenario", "nobs cannot"],
            "{}",
            screens[0]
        );
        assert!(bottom(&before).contains("─ ↓7 ─╯"), "{}", screens[0]);
        assert_eq!(
            details_rows(&after),
            ["scenario", "nobs cannot", "read"],
            "{}",
            screens[1]
        );
        assert!(bottom(&after).contains("─ ↑1 ↓6 ─╯"), "{}", screens[1]);
    }

    #[test]
    fn a_wide_details_line_goes_on_in_the_next_line_and_loses_no_letter() {
        let path = "/srv/sonda/scenarios/interface-flap.yaml";
        let mut model = sonda_details(
            r#"{"current_rate":1.0,"total_events":3359}"#,
            &format!(r#"{{"file":"{path}"}}"#),
        );
        focus_tabs(&mut model);
        let mut rows = details_rows(&drawn_buffer(&mut model, 60, 15));
        let overflow = sonda_overflow(&model, Rect::new(0, 0, 60, 15));
        model.set_details_overflow(overflow);
        for _ in 0..overflow {
            press(&mut model, 'j');
            rows.extend(details_rows(&drawn_buffer(&mut model, 60, 15)).pop());
        }

        let joined = rows.concat().replace(' ', "");
        for text in ["current_rate1.0", "total_events3359", path] {
            assert!(joined.contains(text), "{text}\n{}", rows.join("\n"));
        }
    }

    fn focused_cells(buffer: &Buffer, symbol: &str) -> Vec<(u16, u16)> {
        let focused = theme().focused_border();
        let area = buffer.area;
        (0..area.height)
            .flat_map(|y| (0..area.width).map(move |x| (x, y)))
            .filter(|&at| {
                let cell = &buffer[at];
                cell.symbol() == symbol
                    && Some(cell.fg) == focused.fg
                    && cell.modifier.contains(focused.add_modifier)
            })
            .collect()
    }

    fn doubles(buffer: &Buffer) -> Vec<String> {
        focused_cells(buffer, "╭")
            .into_iter()
            .map(|(x, y)| {
                let title: String = (x + 1..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .take_while(|symbol| *symbol != "─" && *symbol != "╮")
                    .collect();
                title.trim().to_string()
            })
            .collect()
    }

    pub(crate) fn one_double(buffer: &Buffer, title: &str) -> bool {
        matches!(&doubles(buffer)[..], [shown] if shown.starts_with(title))
    }

    const DEPTHS: [Depth; 4] = [
        Depth::TrueColor,
        Depth::Ansi256,
        Depth::Ansi16,
        Depth::NoColor,
    ];

    fn themed(depth: Depth) -> Model {
        let mut model = services_bench();
        model.set_theme(Theme::new(depth));
        model
    }

    fn cell_style(buffer: &Buffer, needle: &str) -> Style {
        let rows = rows_of(buffer);
        let y = rows
            .iter()
            .position(|row| row.contains(needle))
            .unwrap_or_else(|| panic!("{needle} not in\n{}", rows.join("\n")));
        let x = rows[y][..rows[y].find(needle).unwrap()].chars().count();
        buffer[(u16::try_from(x).unwrap(), u16::try_from(y).unwrap())].style()
    }

    #[test]
    fn with_no_colour_no_cell_of_a_drawn_screen_has_a_colour() {
        let mut help = services_bench();
        press(&mut help, '?');
        for mut model in [services_bench(), help, devices_bench(), lab_bench(2)] {
            model.set_theme(Theme::new(Depth::NoColor));
            for (width, height) in [(60, 15), (100, 30)] {
                let buffer = drawn_buffer(&mut model, width, height);
                let coloured: Vec<_> = buffer
                    .content()
                    .iter()
                    .filter(|cell| cell.fg != Color::Reset || cell.bg != Color::Reset)
                    .map(|cell| cell.symbol().to_string())
                    .collect();
                assert!(coloured.is_empty(), "{coloured:?}");
            }
        }
    }

    #[test]
    fn full_colour_paints_the_background_of_an_empty_cell_and_16_colours_do_not() {
        let empty = |depth| {
            let buffer = drawn_buffer(&mut themed(depth), 100, 30);
            let below_the_header = 2 * usize::from(buffer.area.width);
            let at = buffer.content()[below_the_header..]
                .iter()
                .position(|cell| cell.symbol() == " ")
                .unwrap();
            buffer.content()[below_the_header + at].bg
        };
        assert_eq!(
            Some(empty(Depth::TrueColor)),
            Theme::new(Depth::TrueColor).background().bg
        );
        assert_eq!(empty(Depth::Ansi16), Color::Reset);
    }

    #[test]
    fn a_selected_row_the_open_tab_and_the_open_workbench_are_drawn_three_ways_in_every_depth() {
        for depth in DEPTHS {
            let buffer = drawn_buffer(&mut themed(depth), 100, 30);
            let row = cell_style(&buffer, "▌● sonda");
            let tab = cell_style(&buffer, "Overview");
            let bench = cell_style(&buffer, "2 services");
            let closed = cell_style(&buffer, "1 devices");

            assert_ne!(row, tab, "{depth:?}");
            assert_ne!(row, bench, "{depth:?}");
            assert_ne!(tab, bench, "{depth:?}");
            assert_ne!(closed, bench, "{depth:?}");
            let theme = Theme::new(depth);
            for (cell, style) in [
                (row, theme.selected_row()),
                (tab, theme.open_tab()),
                (bench, theme.open_workbench()),
                (closed, theme.block()),
                (cell_style(&buffer, "SERVICE"), theme.table_header()),
                (
                    cell_style(&buffer, "services 1 of 1 up"),
                    theme.focused_title(),
                ),
            ] {
                assert!(shows(cell, style), "{depth:?} {cell:?} {style:?}");
            }
        }
    }

    fn shows(cell: Style, style: Style) -> bool {
        style.fg.is_none_or(|fg| cell.fg == Some(fg))
            && style.bg.is_none_or(|bg| cell.bg == Some(bg))
            && cell.add_modifier.contains(style.add_modifier)
            && !cell.add_modifier.intersects(style.sub_modifier)
    }

    fn spot(buffer: &Buffer, needle: &str) -> (u16, u16) {
        let rows = rows_of(buffer);
        let y = rows
            .iter()
            .position(|row| row.contains(needle))
            .unwrap_or_else(|| panic!("{needle} not in\n{}", rows.join("\n")));
        let x = rows[y][..rows[y].find(needle).unwrap()].chars().count();
        (u16::try_from(x).unwrap(), u16::try_from(y).unwrap())
    }

    #[test]
    fn a_table_has_a_bold_dim_header_a_bar_across_the_selected_row_and_numbers_on_the_right() {
        for depth in DEPTHS {
            let theme = Theme::new(depth);
            let mut model = devices_bench();
            model.set_theme(theme);
            let buffer = drawn_buffer(&mut model, 100, 30);
            let screen = rows_of(&buffer).join("\n");
            let (left, y) = spot(&buffer, "▌   srl1");
            let (border, _) = spot(&buffer, "╮╭");

            assert!(shows(cell_style(&buffer, "NAME"), theme.table_header()));
            assert!(!screen.contains("│>"), "{screen}");
            assert!(
                shows(buffer[(left, y)].style(), theme.accent()),
                "{depth:?}"
            );
            for x in left..border {
                let cell = buffer[(x, y)].style();
                assert!(shows(cell, theme.selected_row()), "{depth:?} {x}\n{screen}");
            }
            let (title, _) = spot(&buffer, "ALRT");
            let (count, _) = spot(&buffer, "▲ 1 ");
            assert_eq!(count + 2, title + 3, "{screen}");
        }
    }

    #[test]
    fn a_wide_table_is_as_wide_as_its_columns_with_two_cells_between_them() {
        let columns = [
            Column {
                grow: true,
                ..column("NAME", 4)
            },
            column("KIND", 7),
            column("STATE", 5),
        ];
        let rows = vec![table_row(vec![
            Line::from("srl1"),
            Line::from("srlinux"),
            Line::from("up"),
        ])];
        let screen = painted(120, 4, |frame| {
            table(
                frame,
                frame.area(),
                &columns,
                rows,
                0,
                false,
                Theme::new(Depth::Ansi16),
            );
        });

        assert_eq!(screen[0], "  NAME  KIND     STATE", "{screen:?}");
        assert_eq!(screen[1], "  srl1  srlinux  up", "{screen:?}");
    }

    #[test]
    fn a_table_drops_its_columns_in_order_before_it_cuts_the_name() {
        for sign in ["", "🔥 "] {
            assert_columns_leave_before_the_name_is_cut(sign);
        }
    }

    fn assert_columns_leave_before_the_name_is_cut(sign: &str) {
        let name = format!("{sign}leaf-switch1");
        let columns = [
            Column {
                grow: true,
                ..column("NAME", text_width(&name))
            },
            Column {
                cramped: Cramped::Leaves(1),
                ..column("KIND", 7)
            },
            Column {
                cramped: Cramped::Leaves(0),
                ..column("PORT", 4)
            },
            Column {
                cramped: Cramped::Narrows,
                ..column("STATE", 10)
            },
        ];
        for (width, expected) in [
            (41, "  leaf-switch1  srlinux  8080  ● degraded"),
            (37, " leaf-switch1 srlinux 8080 ● degraded"),
            (36, "  leaf-switch1  srlinux  ● degraded"),
            (32, " leaf-switch1 srlinux ● degraded"),
            (31, "  leaf-switch1  ● degraded"),
            (24, " leaf-switch1 ● degraded"),
            (23, " leaf-switch1 ● degrad…"),
            (18, " leaf-switch1 ● d…"),
            (17, "  leaf-switch1  ●"),
            (15, " leaf-switch1 ●"),
            (14, " leaf-switc… ●"),
        ] {
            let rows = vec![table_row(vec![
                Line::from(name.clone()),
                Line::from("srlinux"),
                Line::from("8080"),
                Line::from(theme().marked("degraded", "degraded")),
            ])];
            let width = width + u16::try_from(text_width(sign)).unwrap();
            let screen = painted(width, 4, |frame| {
                table(frame, frame.area(), &columns, rows, 0, false, theme());
            });
            assert_eq!(
                without_filler(&screen[1]),
                expected.replacen("leaf", &format!("{sign}leaf"), 1),
                "{width}: {screen:?}"
            );
        }
    }

    fn without_filler(row: &str) -> String {
        row.replace("🔥 ", "🔥").replace("🔧 ", "🔧")
    }

    fn left_pane(rows: &[String]) -> Vec<String> {
        rows.iter()
            .filter_map(|row| row.split_once("││"))
            .map(|(left, _)| left.trim_start_matches(['│', '▌', ' ']).to_string())
            .collect()
    }

    fn assert_rows_start(rows: &[String], starts: &[&str]) {
        for start in starts {
            assert!(
                rows.iter().any(|row| row.starts_with(start)),
                "no row starts with {start:?}\n{}",
                rows.join("\n")
            );
        }
    }

    #[test]
    fn the_devices_list_at_60_columns_holds_each_name() {
        let listed = |second: &str, emoji: bool| {
            let mut model = devices_model(environment_located("infrahub"));
            model.set_theme(theme().with_emoji(emoji));
            let mut list = model.devices().to_vec();
            list[1].name = second.to_string();
            list[1].maintenance = emoji;
            model.apply(Update::Devices(Ok(list)));
            model.apply(Update::Metrics(Ok(peer_samples(2.0))));
            model.apply(Update::Alerts(Ok(vec![alert(
                "srl1",
                "BgpSessionNotUp",
                "2026-11-09T13:53:32Z",
            )])));
            left_pane(&drawn(&mut model, 60, 15))
                .iter()
                .map(|row| without_filler(row))
                .collect::<Vec<_>>()
        };
        let named = |second: &str| listed(second, false);

        assert_rows_start(&named("srl2"), &["srl1 ● degraded", "srl2 ● down"]);
        assert_rows_start(
            &named("nobs-t-srl2"),
            &["srl1        ● d…", "nobs-t-srl2 ● d…"],
        );
        assert_rows_start(
            &named("nobs-t-srl2-x"),
            &["srl1          ● ", "nobs-t-srl2-x ● "],
        );

        let signed = |second: &str| listed(second, true);
        assert_rows_start(&signed("srl2"), &["srl1  ● degraded", "🔧 srl2 ● down"]);
        assert_rows_start(
            &signed("nobs-t-srl2"),
            &["srl1          ● ", "🔧 nobs-t-srl2  ● "],
        );
        assert_rows_start(
            &signed("nobs-t-srl2-x"),
            &["srl1           ● ", "🔧 nobs-t-srl2-x ● "],
        );
    }

    #[test]
    fn two_names_that_differ_at_the_end_are_told_apart_at_every_width() {
        for emoji in [false, true] {
            let mut alerts = devices_model(environment_located("infrahub"));
            alerts.set_theme(theme().with_emoji(emoji));
            let firing = |peer: &str| {
                let mut alert = alert("srl1", "BgpSessionNotUp", "2026-11-09T13:53:32Z");
                for (label, value) in [("peer_address", peer), ("severity", "warning")] {
                    alert.labels.insert(label.to_string(), value.to_string());
                }
                alert
            };
            alerts.apply(Update::Alerts(Ok(vec![
                firing("10.1.2.2"),
                firing("10.1.2.3"),
            ])));
            press(&mut alerts, '3');

            let mut devices = devices_model(environment_located("infrahub"));
            devices.set_theme(theme().with_emoji(emoji));
            let first = devices.devices()[0].clone();
            let names = ["leaf-01", "leaf-02"];
            let list = names.map(|name| {
                let mut device = first.clone();
                device.name = name.to_string();
                device.maintenance = true;
                device
            });
            devices.apply(Update::Devices(Ok(list.to_vec())));
            let samples = names.into_iter().flat_map(|name| {
                peer_samples(1.0).into_iter().map(move |mut sample| {
                    sample.labels.insert("device".to_string(), name.to_string());
                    sample
                })
            });
            devices.apply(Update::Metrics(Ok(samples.collect())));

            for width in 60..=150 {
                let screen = drawn(&mut alerts, width, 15).join("\n");
                for peer in ["10.1.2.2", "10.1.2.3"] {
                    let name = format!("BgpSessionNotUp {peer} ");
                    assert!(screen.contains(&name), "{width} {emoji}\n{screen}");
                }
                let rows = left_pane(&drawn(&mut devices, width, 15));
                for name in names {
                    let whole = rows
                        .iter()
                        .any(|row| row.contains(&format!("{name} ")) && row.contains("● ok"));
                    assert!(whole, "{width} {emoji}\n{}", rows.join("\n"));
                }
            }
        }
    }

    #[test]
    fn the_other_lists_at_60_columns_hold_each_name() {
        for emoji in [false, true] {
            assert_the_other_lists_hold_each_name(theme().with_emoji(emoji));
        }
    }

    fn assert_the_other_lists_hold_each_name(theme: Theme) {
        let mut nodes = nodes_of(2);
        nodes.set_theme(theme);
        let mut list = nodes.nodes().to_vec();
        for (index, node) in list.iter_mut().enumerate() {
            node.name = format!("nobs-t-srl{index}");
        }
        nodes.apply(Update::Nodes(Ok(list)));
        assert_rows_start(
            &left_pane(&drawn(&mut nodes, 60, 15)),
            &["nobs-t-srl0 ● runni…", "nobs-t-srl1 ● runni…"],
        );

        let mut chapters = chapters_named(|index| format!("nobs-t-chapter-{index}"));
        chapters.set_theme(theme);
        assert_rows_start(
            &left_pane(&drawn(&mut chapters, 60, 15)),
            &["nobs-t-chapter-0 ○", "nobs-t-chapter-1 ○"],
        );

        let mut services = opened("packt");
        services.set_theme(theme);
        services.apply(every_service_up(0));
        assert_rows_start(
            &left_pane(&drawn(&mut services, 60, 15)),
            &["● alertmanager ", "● prometheus ", "● sonda-server "],
        );

        let mut interfaces = interfaces_of(2);
        interfaces.set_theme(theme);
        let mut list = interfaces.devices().to_vec();
        for (index, interface) in list[0].interfaces.iter_mut().enumerate() {
            interface.name = format!("GigabitEthernet0/0/{index}.1");
        }
        interfaces.apply(Update::Devices(Ok(list)));
        let screen = drawn(&mut interfaces, 60, 15).join("\n");
        for name in ["GigabitEthernet0/0/0.1", "GigabitEthernet0/0/1.1"] {
            assert!(screen.contains(&format!("{name} ")), "{screen}");
        }
        assert!(screen.contains(" ADMIN OPER"), "{screen}");

        let mut kept = Vec::new();
        for length in 1..60 {
            let mut list = interfaces.devices().to_vec();
            list[0].interfaces[0].name = "x".repeat(length);
            list[0].interfaces[1].name = "y".to_string();
            interfaces.apply(Update::Devices(Ok(list)));
            let rows = drawn(&mut interfaces, 100, 30);
            let titles = row_with(&rows, "INTERFACE");
            let shown = ["INTENT", "ADMIN", "OPER", "PEER", "BGP"]
                .into_iter()
                .filter(|title| titles.contains(title))
                .collect::<Vec<_>>()
                .join(" ");
            if kept.last() != Some(&shown) {
                kept.push(shown);
            }
        }
        let order = [
            "INTENT ADMIN OPER PEER BGP",
            "ADMIN OPER PEER BGP",
            "ADMIN OPER BGP",
            "ADMIN OPER",
            "OPER",
            "",
        ];
        assert_eq!(kept, order);

        let mut alerts = devices_model(environment_located("infrahub"));
        alerts.set_theme(theme);
        let named = |peer: &str| {
            let mut alert = alert("srl1", "BgpSessionNotUpForTooLong", "2026-11-09T13:53:32Z");
            alert
                .labels
                .insert("peer_address".to_string(), peer.to_string());
            alert
        };
        alerts.apply(Update::Alerts(Ok(vec![
            named("10.1.99.2"),
            named("10.1.99.3"),
        ])));
        press(&mut alerts, '3');
        let screen = drawn(&mut alerts, 60, 15).join("\n");
        for peer in ["10.1.99.2", "10.1.99.3"] {
            let name = format!("BgpSessionNotUpForTooLong {peer} ");
            assert!(screen.contains(&name), "{screen}");
        }
    }

    #[test]
    fn the_services_list_at_60_columns_shows_a_word_only_on_a_row_that_is_not_good() {
        for emoji in [false, true] {
            let mut model = services_listed(&[
                ("alertmanager", "running", ""),
                ("grafana", "running", "healthy"),
                ("infrahub-server", "running", "unknown"),
                ("loki", "running", "unhealthy"),
                ("prometheus", "exited", ""),
            ]);
            model.set_theme(theme().with_emoji(emoji));

            let rows = drawn(&mut model, 60, 15);

            for expected in [
                "● alertmanager     ›│",
                "● grafana          ›│",
                "● infrahub-server  ›│",
                "● loki    degraded ›│",
                "● pro…eus exit 137 ›│",
            ] {
                assert!(row_with(&rows, expected).starts_with('│'));
            }
        }
    }

    #[test]
    fn stopped_services_of_one_family_draw_different_names_at_60_columns() {
        let names = [
            "infrahub-cache",
            "infrahub-database",
            "infrahub-message-queue",
            "infrahub-server",
            "infrahub-task-manager",
            "infrahub-task-worker",
        ];
        let stopped = names.map(|name| nobs_core::lab::Service {
            exit_code: Some(2),
            ..row(name, "exited")
        });
        for emoji in [false, true] {
            let mut model = opened("packt");
            model.apply(listing(0, Ok(stopped.to_vec())));
            model.set_theme(theme().with_emoji(emoji));

            let rows = drawn(&mut model, 60, 15);

            for expected in [
                "● infr…ache exit 2 ›│",
                "● infr…base exit 2 ›│",
                "● infr…ueue exit 2 ›│",
                "● infr…rver exit 2 ›│",
                "● infr…ager exit 2 ›│",
                "● infr…rker exit 2 ›│",
            ] {
                assert!(row_with(&rows, expected).starts_with('│'));
            }
        }
    }

    #[test]
    fn a_name_is_cut_in_the_middle_by_the_cells_it_takes() {
        assert_eq!(cut_middle("infrahub-server", 15), "infrahub-server");
        assert_eq!(cut_middle("infrahub-server", 10), "infr…erver");
        assert_eq!(cut_middle("日本語日本語", 7), "日…本語");
    }

    fn services_listed(services: &[(&str, &str, &str)]) -> Model {
        let mut model = opened("packt");
        let listed = services
            .iter()
            .map(|(name, state, health)| nobs_core::lab::Service {
                health: health.to_string(),
                exit_code: (*state == "exited").then_some(137),
                ..row(name, state)
            })
            .collect();
        model.apply(listing(0, Ok(listed)));
        model
    }

    fn assert_services_rows(model: &mut Model, (width, height): (u16, u16), expected: &[&str]) {
        let rows: Vec<String> = left_pane(&drawn(model, width, height))
            .iter()
            .map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        for row in expected {
            assert!(
                rows.iter().any(|shown| shown == row),
                "{width}: no row {row:?}\n{}",
                rows.join("\n")
            );
        }
    }

    #[test]
    fn a_running_service_with_a_bad_health_shows_its_health_word_when_health_has_left() {
        let mut short = services_listed(&[
            ("grafana", "running", ""),
            ("loki", "running", "unhealthy"),
            ("telegraf", "running", ""),
        ]);
        let expected = ["● grafana ›", "● loki degraded ›", "● telegraf ›"];
        assert_services_rows(&mut short, (60, 15), &expected);

        let mut long = services_listed(&[
            ("infrahub-server", "running", ""),
            ("loki", "running", "unhealthy"),
            ("prometheus", "exited", ""),
        ]);
        let expected = [
            "SERVICE STATE",
            "● infrahub-server running ›",
            "● loki degraded ›",
            "● prometheus exited (137) ›",
        ];
        assert_services_rows(&mut long, (80, 24), &expected);
    }

    #[test]
    fn an_external_service_that_does_not_answer_shows_its_health_word() {
        let mut short = services_listed(&[
            ("sot", "external", "down"),
            ("sonda", "external", "http 503"),
            ("logs", "external", "ok"),
        ]);
        let expected = [
            "SERVICE STATE",
            "○ sot down ›",
            "○ sonda http 503 ›",
            "○ logs external ›",
        ];
        assert_services_rows(&mut short, (60, 15), &expected);

        let mut long = services_listed(&[
            ("infrahub", "external", "down"),
            ("nautobot-server", "external", "http 503"),
        ]);
        let expected = ["SERVICE", "○ infrahub down ›", "○ nauto…server 503 ›"];
        assert_services_rows(&mut long, (60, 15), &expected);
    }

    #[test]
    fn a_painted_services_row_holds_the_word_of_its_colour_at_every_width() {
        let services = [
            ("grafana", "running", "healthy", "running"),
            ("infrahub-server", "running", "down", "down"),
            ("loki", "running", "unhealthy", "degraded"),
            ("prometheus", "restarting", "down", "down"),
            ("sot", "external", "http 503", "http 503"),
            ("telegraf", "exited", "down", "exited (137)"),
            ("vault", "external", "down", "down"),
        ];
        let listed = services.map(|(name, state, health, _)| (name, state, health));
        for emoji in [false, true] {
            let mut model = services_listed(&listed);
            model.set_theme(theme().with_emoji(emoji));
            for width in 60..=150 {
                let rows = left_pane(&drawn(&mut model, width, 24));
                let titles = row_with(&rows, "SERVICE");
                let health_drawn = titles.contains("HEALTH");
                let state_drawn = titles.contains("STATE");
                for (name, _, _, word) in &services[1..] {
                    let word = match *word {
                        "http 503" if !state_drawn => " 503",
                        "exited (137)" if !state_drawn => "exit 137",
                        word => word,
                    };
                    let start = &name[..2];
                    let row = rows
                        .iter()
                        .find(|row| row.chars().skip(2).collect::<String>().starts_with(start))
                        .unwrap_or_else(|| panic!("{width} {name}\n{}", rows.join("\n")));
                    assert!(row.contains(word), "{width} {word}: {row}");
                    let good = row.contains("running") || row.contains("external");
                    assert!(health_drawn || !good, "{width}: {row}");
                }
            }
        }
    }

    #[test]
    fn the_word_of_a_services_row_has_the_colour_of_the_row_or_its_own_when_selected() {
        for (names, word) in [
            (["db", "sot"], "http 503"),
            (["alertmanager", "infrahub-server"], "503"),
        ] {
            for depth in DEPTHS {
                let theme = Theme::new(depth);
                let mut model = services_listed(&[
                    (names[0], "running", "unhealthy"),
                    (names[1], "running", "http 503"),
                ]);
                model.set_theme(theme);

                let buffer = drawn_buffer(&mut model, 60, 15);

                let selected = cell_style(&buffer, "degraded ›│");
                assert!(shows(selected, theme.warning()), "{depth:?} {selected:?}");
                assert!(shows(selected, theme.selected_row()), "{depth:?}");
                let painted = cell_style(&buffer, &format!("{word} ›│"));
                assert!(shows(painted, theme.chip(Role::Warning)), "{depth:?}");
                assert_eq!(painted, cell_style(&buffer, &names[1][..3]), "{depth:?}");
            }
        }
    }

    #[test]
    fn a_state_in_a_list_is_coloured_text_in_a_detail_pane_a_chip_and_a_cut_table_draws_a_scrollbar_on_its_edge(
    ) {
        for depth in DEPTHS {
            let theme = Theme::new(depth);
            let buffer = drawn_buffer(&mut themed(depth), 100, 30);
            let listed = cell_style(&buffer, "running");
            assert!(shows(listed, theme.good()), "{depth:?}");
            let rows = rows_of(&buffer);
            let (_, y) = spot(&buffer, "│ state ");
            let row = &rows[usize::from(y)];
            let x = row[..row.find("running").unwrap()].chars().count();
            let chip = buffer[(u16::try_from(x).unwrap(), y)].style();
            assert!(shows(chip, theme.chip(Role::Good)), "{depth:?}");

            let mut model = devices_of(30);
            model.set_theme(theme);
            let buffer = drawn_buffer(&mut model, 60, 15);
            let (border, _) = spot(&buffer, "╮╭");
            let (_, top) = spot(&buffer, "▌");
            let thumb = &buffer[(border, top)];
            assert_eq!(thumb.symbol(), "█", "{}", rows_of(&buffer).join("\n"));
            assert!(shows(thumb.style(), theme.accent()), "{depth:?}");
        }
    }

    #[test]
    fn the_scrollbar_thumb_stands_where_the_shown_rows_are_in_the_list() {
        let thumb_rows = |times: usize| {
            let buffer = drawn_buffer(&mut moved(devices_of(30), 'j', times), 60, 15);
            let (border, _) = spot(&buffer, "╮╭");
            (0..buffer.area.height)
                .filter(|&y| buffer[(border, y)].symbol() == "█")
                .collect::<Vec<u16>>()
        };

        assert_eq!(thumb_rows(0), [4], "top");
        assert_eq!(thumb_rows(10), [5], "middle");
        assert_eq!(thumb_rows(20), [7], "lower");
        assert_eq!(thumb_rows(29), [8], "end");
    }

    #[test]
    fn without_unicode_the_tab_row_marks_the_hidden_tabs_in_ascii() {
        let tabs = [Tab::Overview, Tab::Interfaces, Tab::Timeline, Tab::Logs];
        let theme = Theme::new(Depth::NoColor).with_ascii(true);

        let line = tab_line(&tabs, Tab::Timeline, true, 16, theme, |_| None).to_string();

        assert!(line.starts_with("< ") && line.ends_with(" >"), "{line}");
    }

    #[test]
    fn without_unicode_the_selected_row_keeps_the_greater_than_mark() {
        let mut model = devices_bench();
        model.set_theme(Theme::new(Depth::NoColor).with_ascii(true));
        let screen = drawn(&mut model, 100, 30).join("\n");

        assert!(screen.contains("│>   srl1"), "{screen}");
        assert!(!screen.contains('▌'), "{screen}");
    }

    #[test]
    fn the_key_of_a_key_hint_is_styled_apart_from_its_label() {
        let theme = Theme::new(Depth::TrueColor);
        let [key, label] = hint_spans("[ ] tab", theme);
        assert_eq!((key.content.as_ref(), key.style), ("[ ]", theme.key()));
        assert_eq!(
            (label.content.as_ref(), label.style),
            (" tab", theme.key_label())
        );
        let [key, _] = hint_spans("Enter open the device", theme);
        assert_eq!(key.content, "Enter");

        let mut model = themed(Depth::TrueColor);
        let buffer = drawn_buffer(&mut model, 100, 30);
        let key_row = rows_of(&buffer).last().unwrap().clone();
        assert!(key_row.starts_with(" Tab next tab"), "{key_row}");
        let row = u16::try_from(rows_of(&buffer).len() - 1).unwrap();
        assert_eq!(buffer[(1, row)].style().fg, theme.key().fg);
        assert_eq!(buffer[(5, row)].style().fg, theme.key_label().fg);
    }

    #[test]
    fn a_focused_box_and_an_unfocused_box_are_rounded_and_differ_in_border_style() {
        let mut model = services_bench();
        let buffer = drawn_buffer(&mut model, 100, 30);
        let rows = rows_of(&buffer);
        let y = rows
            .iter()
            .position(|row| row.contains("╭ services"))
            .unwrap();
        let corner = |nth: usize| {
            let (x, _) = rows[y]
                .chars()
                .enumerate()
                .filter(|(_, letter)| *letter == '╭')
                .nth(nth)
                .unwrap();
            let at = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
            (buffer[at].symbol().to_string(), buffer[at].style())
        };
        let (focused_symbol, focused) = corner(0);
        let (other_symbol, other) = corner(1);

        assert_eq!(focused_symbol, "╭");
        assert_eq!(other_symbol, "╭");
        assert_eq!(focused.fg, theme().focused_border().fg);
        assert_eq!(other.add_modifier, theme().border().add_modifier);
        assert_ne!(focused, other);
    }

    #[test]
    fn a_box_on_top_draws_the_double_border_and_the_pane_under_it_the_single_one() {
        let escape = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        let builds: [(Build, &str); 3] = [
            (services_bench, "services"),
            (devices_bench, "devices"),
            (|| lab_bench(2), "chapters"),
        ];
        for (build, under) in builds {
            let mut model = build();
            press(&mut model, '?');
            for (width, height) in [(60, 15), (100, 30)] {
                let buffer = drawn_buffer(&mut model, width, height);
                let rows = rows_of(&buffer);
                assert!(one_double(&buffer, "keys"), "{under}\n{}", rows.join("\n"));
            }
            handle(&mut model, escape);
            for (width, height) in [(60, 15), (100, 30)] {
                let buffer = drawn_buffer(&mut model, width, height);
                let rows = rows_of(&buffer);
                assert!(one_double(&buffer, under), "{}", rows.join("\n"));
            }
        }

        let mut model = devices_bench();
        open_tab(&mut model, Tab::Timeline);
        focus_tabs(&mut model);
        handle(
            &mut model,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        for (width, height) in [(60, 15), (100, 30)] {
            let buffer = drawn_buffer(&mut model, width, height);
            let screen = rows_of(&buffer).join("\n");
            assert!(one_double(&buffer, "log"), "{screen}");
            assert!(screen.contains("╭ srl1 "), "{screen}");
        }
        handle(&mut model, escape);
        for (width, height) in [(60, 15), (100, 30)] {
            let buffer = drawn_buffer(&mut model, width, height);
            let rows = rows_of(&buffer);
            assert!(one_double(&buffer, "srl1"), "{}", rows.join("\n"));
        }
    }

    #[test]
    fn in_the_sonda_tab_the_inner_box_with_the_focus_draws_the_double_border_and_the_pane_the_single_one(
    ) {
        let mut sonda = sonda_details(r#"{"state":"running"}"#, r#"{"name":"cpu"}"#);
        let mut seen = Vec::new();
        let mut screens = Vec::new();
        let steps: [&[KeyCode]; 3] = [&[KeyCode::Enter], &[KeyCode::Esc, KeyCode::Esc], &[]];
        for step in steps {
            for width in [60, 100] {
                let height = if width == 60 { 15 } else { 30 };
                let buffer = drawn_buffer(&mut sonda, width, height);
                let rows = rows_of(&buffer);
                screens.push(rows.join("\n"));
                let tab_row = sonda_row(&rows);
                let beside = |cells: Vec<(u16, u16)>, step: i16| {
                    cells.into_iter().any(|(x, y)| {
                        x.checked_add_signed(step)
                            .is_some_and(|x| buffer[(x, y)].symbol() == "│")
                    })
                };
                let scenarios = beside(focused_cells(&buffer, "╭"), -2);
                let details = beside(focused_cells(&buffer, "╮"), 1);
                seen.push((sonda.focus(), doubles(&buffer), scenarios, details, tab_row));
            }
            if sonda.focus() == Focus::Lines {
                assert_eq!(
                    key_line(&sonda, 60),
                    [" Tab next tab  n load  d delete  a actions  ? help"]
                );
            }
            for code in step {
                handle(&mut sonda, KeyEvent::new(*code, KeyModifiers::NONE));
            }
        }

        let row = |text: &str| Some(text.to_string());
        let untitled = || vec![String::new()];
        let stacks = || vec!["services 7 of 7 up".to_string()];
        assert_eq!(
            seen,
            [
                (
                    Focus::Tabs,
                    untitled(),
                    true,
                    false,
                    row("q quit  r refresh  n load")
                ),
                (
                    Focus::Tabs,
                    untitled(),
                    true,
                    false,
                    row("q quit  r refresh  n load  d delete")
                ),
                (
                    Focus::Lines,
                    untitled(),
                    false,
                    true,
                    row("q quit  r refresh  n load")
                ),
                (
                    Focus::Lines,
                    untitled(),
                    false,
                    true,
                    row("q quit  r refresh  n load  d delete")
                ),
                (Focus::List, stacks(), false, false, None),
                (Focus::List, stacks(), false, false, None),
            ],
            "{}",
            screens.join("\n\n")
        );

        press(&mut sonda, '?');
        press(&mut sonda, '?');
        let help = drawn(&mut sonda, 60, 15).join("\n");
        assert!(
            help.contains("│sonda tab: Enter details  n load  d delete  r refresh"),
            "{help}"
        );
    }

    #[test]
    fn an_answered_question_or_the_filter_leaves_the_double_border_on_the_box_that_had_it() {
        let cases: [(Build, char, Option<&str>, &str); 2] = [
            (services_bench, 'X', None, "services"),
            (devices_bench, 'm', Some("srl"), "devices"),
        ];
        for (build, question, filter, title) in cases {
            let mut asked = build();
            press(&mut asked, question);
            assert!(asked.question().is_some(), "{title}");
            let buffer = drawn_buffer(&mut asked, 60, 15);
            assert_eq!(doubles(&buffer), ["question"], "{title}");
            code(&mut asked, KeyCode::Esc);
            let mut models = vec![build(), asked];
            if let Some(filter) = filter {
                let mut filtered = build();
                press(&mut filtered, '/');
                filter.chars().for_each(|typed| press(&mut filtered, typed));
                assert!(filtered.typed_filter().is_some(), "{title}");
                models.push(filtered);
            }
            for mut model in models {
                let buffer = drawn_buffer(&mut model, 60, 15);

                assert!(
                    one_double(&buffer, title),
                    "{}",
                    rows_of(&buffer).join("\n")
                );
            }
        }
    }

    #[test]
    fn the_chooser_draws_the_double_border() {
        let mut model = Model::new(start(many_stacks(3)));
        for (width, height) in [(60, 15), (100, 30)] {
            let buffer = drawn_buffer(&mut model, width, height);

            assert_eq!(
                doubles(&buffer),
                ["environments found"],
                "{}",
                rows_of(&buffer).join("\n")
            );
        }
    }

    #[test]
    fn the_nodes_and_interfaces_mark_shows_only_with_the_focus_on_their_pane() {
        let mut model = lab_bench(1);
        let screen = drawn(&mut model, 60, 15).join("\n");
        assert!(!screen.contains("▌nobs-t-"), "{screen}");
        assert!(screen.contains("▌ ch1"), "{screen}");

        focus_tabs(&mut model);
        let screen = drawn(&mut model, 60, 15).join("\n");
        assert!(screen.contains("▌nobs-t-"), "{screen}");
        assert!(screen.contains("▌ ch1"), "{screen}");

        let mut model = devices_model(environment_located("infrahub"));
        open_tab(&mut model, Tab::Interfaces);
        let screen = drawn(&mut model, 60, 15).join("\n");
        assert!(!screen.contains("▌ ethernet"), "{screen}");

        focus_tabs(&mut model);
        let screen = drawn(&mut model, 60, 15).join("\n");
        assert!(screen.contains("▌ ethernet-1/1 "), "{screen}");
    }

    #[test]
    fn a_list_whose_rows_all_fit_has_no_mark() {
        let builds: [(&str, Build); 7] = [
            ("stacks and services", || stacks_of(3)),
            ("chooser", || Model::new(start(many_stacks(3)))),
            ("devices and alerts", || {
                devices_model(environment_located("infrahub"))
            }),
            ("timeline", || {
                let mut model = devices_bench();
                open_tab(&mut model, Tab::Timeline);
                model
            }),
            ("interfaces", || {
                let mut model = devices_model(environment_located("infrahub"));
                open_tab(&mut model, Tab::Interfaces);
                model
            }),
            ("sonda", || {
                let mut model = opened("a");
                model.apply(every_service_up(0));
                sonda_rows(&mut model);
                open_tab(&mut model, Tab::Sonda);
                model
            }),
            ("nodes and chapters", || lab_bench(2)),
        ];
        for (label, build) in builds {
            for (width, height) in [(60, 15), (100, 30)] {
                let rows = drawn(&mut build(), width, height);
                let screen = rows.join("\n");
                let lists: Vec<&str> = rows
                    .iter()
                    .map(|row| match label {
                        "devices and alerts" => row
                            .split("││")
                            .next()
                            .and_then(|left| left.split("╯╰").next())
                            .unwrap_or(row),
                        _ => row,
                    })
                    .collect();

                assert!(
                    !lists.concat().contains(['↑', '↓']),
                    "{label} {width}x{height}\n{screen}"
                );
            }
        }
    }

    #[test]
    fn the_mark_fits_beside_alerts_n_at_60_columns_for_every_count_under_1000() {
        let windows = [
            ((99, 1, 199), "↑99 ↓99"),
            ((0, 1, 1000), "↓999"),
            ((999, 1, 1000), "↑999"),
        ];
        let lines = [
            (theme().border(), '├', '─', '┤', "├ alerts 999 ─────────┤"),
            (
                theme().focused_border(),
                '├',
                '─',
                '┤',
                "├ alerts 999 ─────────┤",
            ),
        ];
        for (border, left, fill, right, whole) in lines {
            for count in 0..1000 {
                for (window, mark) in windows {
                    let rows = painted(LEFT_NARROW, 1, |frame| {
                        separator_line(
                            frame,
                            frame.area(),
                            &format!("alerts {count}"),
                            Some(window),
                            border,
                        );
                    });

                    assert!(
                        rows[0].starts_with(&format!("{left} alerts {count} ")),
                        "{}",
                        rows[0]
                    );
                    assert!(
                        rows[0].ends_with(&format!(" {mark} {fill}{right}")),
                        "{}",
                        rows[0]
                    );
                }
            }
            let buffer = painted_on(LEFT_NARROW, 1, |frame| {
                separator_line(
                    frame,
                    frame.area(),
                    "alerts 999",
                    Some((100, 1, 200)),
                    border,
                );
            });
            assert_eq!(rows_of(&buffer)[0], whole);
            for x in [0, LEFT_NARROW - 1] {
                assert_eq!(buffer[(x, 0)].fg, border.fg.unwrap_or(Color::Reset));
                assert!(buffer[(x, 0)].modifier.contains(border.add_modifier));
            }
            assert_eq!(buffer[(2, 0)].fg, Color::Reset);
            assert!(!buffer[(2, 0)].modifier.contains(border.add_modifier));
        }
    }

    fn settled(model: &mut Model, width: u16, height: u16) -> Vec<String> {
        rows_of(&settled_buffer(model, width, height))
    }

    fn settled_buffer(model: &mut Model, width: u16, height: u16) -> Buffer {
        model.tick(model.now(), UNIX_EPOCH, (width, height));
        crate::measure(model, Rect::new(0, 0, width, height));
        painted_on(width, height, |frame| draw(frame, model))
    }

    fn focus_run(model: &mut Model, width: u16, height: u16) {
        settled(model, width, height);
        assert!(model.run_drawn(), "{width}x{height}");
        if model.focus() != Focus::Run {
            press(model, 'o');
        }
        assert_eq!(model.focus(), Focus::Run, "{width}x{height}");
    }

    fn answered(lines: &[String]) -> Model {
        let mut model = running_with(lines);
        model.apply(Update::ActionEnded(End::Exited(0)));
        model
    }

    fn running_with(lines: &[String]) -> Model {
        let mut model = lab_devices_model();
        press(&mut model, 's');
        "show version"
            .chars()
            .for_each(|typed| press(&mut model, typed));
        handle(
            &mut model,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        for line in lines {
            model.apply(Update::ActionLine(line.clone()));
        }
        model
    }

    fn numbered(count: usize) -> Vec<String> {
        (1..=count)
            .map(|index| format!("line {index:02}"))
            .collect()
    }

    fn heights(model: &Model, width: u16, height: u16) -> (u16, u16) {
        let (_, [_, _, _, body, bottom, _]) = regions(model, Rect::new(0, 0, width, height));
        (bottom.height, body.height)
    }

    fn pane_text(buffer: &Buffer) -> Vec<String> {
        details_rows(buffer)
            .into_iter()
            .map(|row| row.replace(NO_BREAK, " "))
            .collect()
    }

    #[test]
    fn the_run_pane_with_the_focus_draws_the_only_double_border() {
        for bench in benches() {
            for (width, height) in [(60, 15), (100, 30)] {
                let mut model = staged(&bench, bench.tabs[0].0, false, Keys::Hints, true);
                let before = settled_buffer(&mut model, width, height);
                focus_run(&mut model, width, height);
                let after = settled_buffer(&mut model, width, height);

                assert!(
                    !doubles(&before)
                        .iter()
                        .any(|shown| shown.starts_with("run")),
                    "{}",
                    rows_of(&before).join("\n")
                );
                assert!(one_double(&after, "run"), "{}", rows_of(&after).join("\n"));
            }
        }
    }

    #[test]
    fn a_turn_measures_and_draws_the_run_rows_wrapped_once_for_its_width() {
        let bench = &benches()[0];
        let mut model = staged(bench, bench.tabs[0].0, false, Keys::Hints, true);
        for line in numbered(60) {
            model.apply(Update::ActionLine(line));
        }
        focus_run(&mut model, 100, 30);
        model.apply(Update::ActionLine("nobs-t-x newest".to_string()));
        model.run_rows(98, |_, _| vec![Line::raw("nobs-t-x wrapped once")]);
        let rows = settled(&mut model, 100, 30);

        assert_ne!(heights(&model, 100, 30).1, 0, "{}", rows.join("\n"));
        assert_eq!(model.run_overflow(), 0, "{}", rows.join("\n"));
        assert!(
            rows.iter().any(|row| row.contains("nobs-t-x wrapped once")),
            "{}",
            rows.join("\n")
        );
        assert!(
            !rows.iter().any(|row| row.contains("nobs-t-x newest")),
            "{}",
            rows.join("\n")
        );
    }

    #[test]
    fn a_workbench_without_body_rows_leaves_every_cell_of_the_run_pane_to_the_pane() {
        let sizes = [(60, 15), (100, 30)];
        let mut cases = 0;
        let mut check = |label: String, tab: Tab, width: u16, height: u16, mut model: Model| {
            for line in numbered(60) {
                model.apply(Update::ActionLine(line));
            }
            focus_run(&mut model, width, height);
            settled(&mut model, width, height);
            let (_, [_, _, _, body, pane, _]) = regions(&model, Rect::new(0, 0, width, height));
            let cells = |paint: &dyn Fn(&mut Frame)| {
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| paint(frame)).unwrap();
                let buffer = terminal.backend().buffer();
                pane.positions()
                    .map(|at| (buffer[at].symbol().to_string(), buffer[at].style()))
                    .collect::<Vec<_>>()
            };
            let screen = cells(&|frame| draw(frame, &model));
            let alone = cells(&|frame| run_pane(frame, pane, &model));

            assert_eq!(model.tab(), tab, "{label}");
            assert_eq!(model.focus(), Focus::Run, "{label}");
            assert_eq!(body.height, 0, "{label}");
            assert!(pane.height > 2, "{label}");
            assert_eq!(screen, alone, "{label}");
            cases += 1;
        };
        for workbench in WORKBENCHES {
            let mut set_up = lab_devices_model().workbench() == workbench;
            for bench in benches() {
                if (bench.build)().workbench() != workbench {
                    continue;
                }
                set_up = true;
                let tabs: &[Tab] = match workbench {
                    Workbench::Devices => (bench.build)().device_tabs(),
                    Workbench::Services => (bench.build)().service_tabs(),
                    Workbench::Lab => &[Tab::Overview],
                    Workbench::Observability => &OBSERVABILITY_TABS,
                };
                for &tab in tabs {
                    for (width, height) in sizes {
                        let label = format!("{} {tab:?} {width}x{height}", bench.selected);
                        let model = staged(&bench, tab, false, Keys::Hints, true);
                        check(label, tab, width, height, model);
                    }
                }
            }
            if workbench == Workbench::Observability {
                set_up = true;
                for (width, height) in sizes {
                    let label = format!("observability {width}x{height}");
                    let mut model = staged(&benches()[0], Tab::Overview, false, Keys::Hints, true);
                    press(&mut model, '3');
                    check(label, Tab::Alerts, width, height, model);
                }
            }
            assert!(set_up, "no setup for {workbench:?}");
        }
        for &tab in lab_devices_model().device_tabs() {
            for (width, height) in sizes {
                let label = format!("lab devices {tab:?} {width}x{height}");
                let mut model = lab_devices_model();
                press(&mut model, 'g');
                for line in numbered(60) {
                    model.apply(Update::ActionLine(line));
                }
                model.apply(Update::ActionEnded(End::Exited(0)));
                open_tab(&mut model, tab);
                assert!(
                    matches!(model.config(), Some((_, Some(kept), _, _)) if kept.lines.len() == 60),
                    "{label}"
                );
                check(label, tab, width, height, model);
            }
        }
        assert_eq!(cases, 32);
    }

    #[test]
    fn the_marks_of_the_run_pane_count_the_rows_hidden_above_and_below() {
        let mut model = answered(&numbered(40));
        focus_run(&mut model, 60, 15);
        let following = settled_buffer(&mut model, 60, 15);
        let run = model.run().unwrap();
        let total = command_rows(run, 58).len() + 40;
        let room = usize::from(heights(&model, 60, 15).0 - 2);
        let hidden = total - room;
        for _ in 0..3 {
            press(&mut model, 'k');
        }
        let moved = settled_buffer(&mut model, 60, 15);
        for _ in 0..hidden {
            press(&mut model, 'k');
        }
        let top = settled_buffer(&mut model, 60, 15);
        let screen = |buffer: &Buffer| rows_of(buffer).join("\n");

        assert!(
            bottom(&following).ends_with(&format!("─ ↑{hidden} ─╯")),
            "{}",
            screen(&following)
        );
        assert!(
            bottom(&moved).ends_with(&format!("─ ↑{} ↓3 ─╯", hidden - 3)),
            "{}",
            screen(&moved)
        );
        assert!(
            bottom(&top).ends_with(&format!("─ ↓{hidden} ─╯")),
            "{}",
            screen(&top)
        );
        assert!(!bottom(&top).contains('↑'), "{}", screen(&top));
    }

    #[test]
    fn with_the_focus_the_run_pane_grows_to_its_rows_up_to_the_whole_middle() {
        for (width, height) in [(100, 30), (60, 15)] {
            for count in [1, 10, 40] {
                let label = format!("{width}x{height} {count} lines");
                let mut model = answered(&numbered(count));
                settled(&mut model, width, height);
                let (main, main_body) = heights(&model, width, height);
                let least = workbench_least(&model);
                let middle = main + main_body;
                let want =
                    command_rows(model.run().unwrap(), usize::from(width - 2)).len() + count + 2;
                focus_run(&mut model, width, height);
                let rows = settled(&mut model, width, height);
                let (pane, body) = heights(&model, width, height);
                press(&mut model, '3');
                press(&mut model, '1');
                settled(&mut model, width, height);
                let tabbed = heights(&model, width, height);
                focus_run(&mut model, width, height);
                handle(&mut model, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
                settled(&mut model, width, height);
                let folded = (heights(&model, width, height).0, model.focus());
                press(&mut model, 'o');
                settled(&mut model, width, height);
                let opened = heights(&model, width, height);

                assert!(main_body >= least, "{label}");
                assert_eq!(pane + body, middle, "{label}");
                assert!(body == 0 || body >= least, "{label}");
                match (count, width) {
                    (1, 100) => {
                        assert!(want <= usize::from(main), "{label}");
                        assert_eq!(pane, main, "{label}");
                    }
                    (1, _) if want <= usize::from(main) => assert_eq!(pane, main, "{label}"),
                    (10, 100) => assert_eq!(usize::from(pane), want, "{label}"),
                    _ => assert_eq!((pane, body), (middle, 0), "{label}"),
                }
                if body == 0 {
                    assert!(rows[2].starts_with('╭'), "{label}\n{}", rows.join("\n"));
                }
                assert_eq!(tabbed, (main, main_body), "{label}");
                assert_eq!(folded, (1, Focus::List), "{label}");
                assert_eq!(opened, (pane, body), "{label}");
            }
        }
    }

    #[test]
    fn a_run_pane_that_is_not_drawn_gives_the_focus_to_the_list_through_measure() {
        let mut model = answered(&numbered(2));
        focus_run(&mut model, 100, 30);
        settled(&mut model, 59, 15);
        let small = model.focus();
        settled(&mut model, 100, 30);
        assert_eq!((small, model.focus()), (Focus::List, Focus::List));

        let chooser = Model::new(start(vec![stack("a", &[]), stack("b", &[])]));
        assert!(chooser.chooser());
        assert!(run_view(&chooser, Rect::new(0, 0, 100, 30)).is_none());

        let services = benches()
            .into_iter()
            .find(|bench| bench.tabs.iter().any(|(tab, _)| *tab == Tab::Sonda))
            .unwrap();
        let mut line = staged(&services, Tab::Sonda, true, Keys::Hints, true);
        settled(&mut line, 60, 15);
        assert_eq!(heights(&line, 60, 15).0, 1);
        assert!(run_view(&line, Rect::new(0, 0, 60, 15)).is_none());
        let mut stops = Vec::new();
        for _ in 0..4 {
            handle(&mut line, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
            settled(&mut line, 60, 15);
            stops.push(line.focus());
        }
        assert!(!stops.contains(&Focus::Run), "{stops:?}");
    }

    #[test]
    fn with_the_focus_every_row_of_the_run_pane_and_of_a_wrapped_line_comes_into_view() {
        let long = (1..=30)
            .map(|index| format!("word{index:02}"))
            .collect::<Vec<_>>()
            .join(" ");
        let mut lines = numbered(20);
        lines.insert(10, long.clone());
        let mut model = answered(&lines);
        focus_run(&mut model, 60, 15);
        settled(&mut model, 60, 15);
        let run = model.run().unwrap();
        let mut expected: Vec<String> = command_rows(run, 58);
        for line in &lines {
            expected.extend(wrapped(line, 58));
        }
        let expected: Vec<String> = expected
            .iter()
            .map(|row| row.replace(NO_BREAK, " ").trim_end().to_string())
            .collect();
        for _ in 0..expected.len() {
            press(&mut model, 'k');
        }

        let mut seen = Vec::new();
        for _ in 0..expected.len() {
            let rows = pane_text(&settled_buffer(&mut model, 60, 15));
            let scroll = model.run_scroll();
            press(&mut model, 'j');
            if model.run_scroll() == scroll {
                seen.extend(rows);
                break;
            }
            seen.push(rows[0].clone());
        }

        assert!(wrapped(&long, 58).len() > 1);
        assert_eq!(seen, expected);
    }

    #[test]
    fn a_moved_up_run_pane_keeps_its_rows_when_wrapped_lines_leave_at_the_limit() {
        let long = "gone ".repeat(40);
        let mut lines = vec![long.clone(); 3];
        lines.extend(numbered(1997));
        let mut model = running_with(&lines);
        focus_run(&mut model, 60, 15);
        settled(&mut model, 60, 15);
        for _ in 0..30 {
            press(&mut model, 'k');
        }
        let before = pane_text(&settled_buffer(&mut model, 60, 15));
        for index in 0..3 {
            model.apply(Update::ActionLine(format!("new {index}")));
        }
        let after = pane_text(&settled_buffer(&mut model, 60, 15));

        assert!(wrapped(&long, 58).len() > 1);
        assert_eq!(model.run().unwrap().lines[0], "line 01");
        assert_eq!(after, before);
    }

    #[test]
    fn with_the_focus_in_the_run_pane_the_key_line_holds_its_keys_and_f_only_while_moved_up() {
        let at_end = " j/k scroll  Esc fold  a actions  ? help";
        let moved_up = " j/k scroll  f follow  Esc fold  a actions  ? help";
        for bench in benches() {
            for (width, height) in [(60, 15), (100, 30)] {
                let mut model = staged(&bench, bench.tabs[0].0, false, Keys::Hints, true);
                let fits = if model.workbench() == Workbench::Lab {
                    " Tab focus  Esc fold  a actions  ? help"
                } else {
                    " Esc fold  a actions  ? help"
                };
                focus_run(&mut model, width, height);
                let rows = settled(&mut model, width, height);
                assert_eq!(rows[rows.len() - 1], fits, "{}", rows.join("\n"));
            }
        }
        let mut model = answered(&numbered(40));
        focus_run(&mut model, 60, 15);
        let following = settled(&mut model, 60, 15);
        press(&mut model, 'k');
        let moved = settled(&mut model, 60, 15);
        press(&mut model, 'j');
        let back = settled(&mut model, 60, 15);

        assert_eq!(following[14], at_end);
        assert_eq!(moved[14], moved_up);
        assert_eq!(back[14], at_end);
    }

    #[test]
    fn the_keys_overlay_names_the_run_panes_keys_only_while_the_pane_is_drawn() {
        let named = |rows: &[String]| rows.iter().any(|row| row.contains(keymap::HELP_RUN));
        for bench in benches() {
            for (width, height) in [(60, 15), (100, 30)] {
                let mut model = staged(&bench, bench.tabs[0].0, false, Keys::Hints, true);
                settled(&mut model, width, height);
                press(&mut model, '?');
                press(&mut model, '?');
                let open = settled(&mut model, width, height);
                press(&mut model, '?');
                handle(&mut model, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
                settled(&mut model, width, height);
                press(&mut model, '?');
                press(&mut model, '?');
                let folded = settled(&mut model, width, height);

                assert!(named(&open), "{}", open.join("\n"));
                assert!(!named(&folded), "{}", folded.join("\n"));
            }
        }
    }

    fn go(model: &mut Model, workbench: Workbench) {
        let at = model
            .workbenches()
            .iter()
            .position(|bench| *bench == workbench)
            .unwrap();
        press(
            model,
            char::from_digit(u32::try_from(at + 1).unwrap(), 10).unwrap(),
        );
    }

    fn listed(model: &Model) -> Vec<String> {
        let layout = help_layout(model, Rect::new(0, 0, 100, 30));
        layout
            .entries
            .into_iter()
            .map(|(key, meaning)| format!("{key}  {meaning}"))
            .chain(layout.notes.into_iter().map(str::to_string))
            .collect()
    }

    fn shown(mut model: Model, workbench: Workbench) -> Vec<String> {
        go(&mut model, workbench);
        listed(&model)
    }

    fn every_overlay(model: &mut Model) -> Vec<Vec<String>> {
        let here = model.workbench();
        let overlays = model
            .workbenches()
            .into_iter()
            .map(|workbench| {
                go(model, workbench);
                listed(model)
            })
            .collect();
        go(model, here);
        overlays
    }

    fn unlisted() -> Model {
        Model::new(Start {
            chooser: false,
            ..start(vec![stack("a", &[])])
        })
    }

    fn no_services() -> Model {
        let mut model = unlisted();
        model.apply(listing(0, Ok(Vec::new())));
        model
    }

    fn only(service: Service) -> Model {
        let mut model = unlisted();
        let name = nobs_core::status::row(service).compose;
        model.apply(Update::Services(
            0,
            defined(&[name]),
            Ok(vec![row(name, "running")]),
        ));
        model
    }

    fn alerts_only() -> Model {
        only(Service::Alerts)
    }

    fn environment() -> Model {
        devices_model(environment_located("infrahub"))
    }

    fn topology() -> Model {
        nodes_model(&fixture("labcli-example"))
    }

    fn project() -> Model {
        nodes_model(&fixture("project-two-node"))
    }

    fn templated(mut model: Model) -> Model {
        let name = model.selected_device().unwrap().name.clone();
        model.apply(Update::Intended(vec![(
            name,
            Ok("set / a b on\n".to_string()),
            Some(Syntax::SrLinux),
        )]));
        model
    }

    fn templated_lab() -> Model {
        templated(lab_devices_model())
    }

    fn templated_environment() -> Model {
        templated(environment())
    }

    fn book_without_chapters() -> Model {
        let dir = fixture("book-lab");
        let located = locate(&dir, Some(&dir)).unwrap();
        Model::new(Start {
            nodes: located.nodes(),
            topology: Some(located.topology()),
            lab: Some(located),
            home: Workbench::Lab,
            chooser: false,
            ..start(Vec::new())
        })
    }

    #[test]
    fn every_entry_and_note_follows_its_need() {
        let labs: [(&str, Build); 9] = [
            ("no lab before an answer", unlisted),
            ("no lab with no services", no_services),
            ("no lab with only alerts", alerts_only),
            ("an environment", environment),
            ("the book lab with devices", lab_devices_model),
            ("the book lab", book_model),
            ("the book lab with no chapters", book_without_chapters),
            ("a topology lab", topology),
            ("sonda", sonda_tab),
        ];
        for (lab, build) in labs {
            for workbench in build().workbenches() {
                let mut model = build();
                go(&mut model, workbench);
                let carriers: Vec<(String, bool)> = keymap::help_table(workbench)
                    .iter()
                    .map(|row| {
                        let had = model.has(row.needs) && (!row.template || model.has_template());
                        (row.hint.entry().0, had)
                    })
                    .chain(["q", "Ctrl-C"].map(|key| (key.to_string(), true)))
                    .chain(
                        ACTIONS
                            .iter()
                            .filter(|action| action.workbench == workbench)
                            .map(|action| (action.key.to_string(), model.has(&action.row.needs()))),
                    )
                    .collect();
                let layout = help_layout(&model, Rect::new(0, 0, 100, 30));

                for (key, _) in &carriers {
                    let had = carriers
                        .iter()
                        .filter(|(carrier, had)| carrier == key && *had)
                        .count();
                    let seen = layout
                        .entries
                        .iter()
                        .filter(|(entry, _)| entry == key)
                        .count();
                    assert_eq!(seen, had, "{key} in the {workbench:?} overlay of {lab}");
                }
                if let Some((note, needs)) = keymap::help_note(workbench) {
                    assert_eq!(
                        layout.notes.contains(&note),
                        model.has(needs),
                        "{note} in {lab}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_full_help_names_the_time_window_when_only_metrics_exist() {
        let entries = shown(only(Service::Metrics), Workbench::Devices);

        assert!(
            entries.contains(&"- +  time window".to_string()),
            "{entries:?}"
        );
    }

    #[test]
    fn each_entry_of_the_work_list_is_listed_only_in_a_lab_that_has_its_thing() {
        use Workbench::{Devices, Lab, Observability, Services};
        let cases: [(Workbench, &str, Build, Build); 39] = [
            (Devices, "m  maintenance", environment, lab_devices_model),
            (Devices, "g  fetch", lab_devices_model, topology),
            (Devices, "G  check all", topology, environment),
            (
                Devices,
                "v  intended or running config",
                templated_lab,
                templated_environment,
            ),
            (
                Devices,
                "n N  next/previous difference",
                templated_lab,
                templated_environment,
            ),
            (Devices, "s  run", lab_devices_model, topology),
            (Devices, "t  type in terminal", lab_devices_model, topology),
            (Devices, "P  push", lab_devices_model, topology),
            (Devices, "F  flap", lab_devices_model, topology),
            (
                Devices,
                "Enter  open / pick alert",
                lab_devices_model,
                no_services,
            ),
            (
                Devices,
                "Enter  open / pick alert",
                alerts_only,
                no_services,
            ),
            (Devices, "- +  time window", environment, no_services),
            (Devices, "f  follow/pause logs", environment, no_services),
            (
                Devices,
                "alerts box: Enter picks the device, opens its timeline",
                environment,
                no_services,
            ),
            (
                Services,
                "Enter  open row or logs",
                environment,
                no_services,
            ),
            (Services, "f  follow/pause logs", environment, no_services),
            (Services, "u  up", environment, book_model),
            (Services, "d  down", environment, book_model),
            (Services, "X  destroy", environment, book_model),
            (Services, "R  reset", environment, book_model),
            (Services, "p  preflight", environment, book_model),
            (Services, "s  status", environment, book_model),
            (
                Services,
                "sonda tab: Enter details  n load  d delete  r refresh",
                sonda_tab,
                no_services,
            ),
            (Observability, "/  filter", environment, no_services),
            (
                Observability,
                "Enter  open the device",
                environment,
                no_services,
            ),
            (Observability, "j k ↑ ↓  move", environment, no_services),
            (
                Observability,
                "f  follow/pause logs",
                environment,
                no_services,
            ),
            (Lab, "D  deploy", book_model, book_without_chapters),
            (Lab, "R  prepare", book_model, book_without_chapters),
            (Lab, "U  update", book_model, book_without_chapters),
            (Lab, "B  rebuild", book_model, book_without_chapters),
            (Lab, "X  destroy", book_model, book_without_chapters),
            (Lab, "S  show", book_model, book_without_chapters),
            (Lab, "P  purge", book_model, topology),
            (Lab, "D  deploy", project, book_without_chapters),
            (Lab, "D  deploy", topology, book_without_chapters),
            (Lab, "R  render", project, topology),
            (Lab, "X  destroy", topology, book_without_chapters),
            (Lab, "S  show", project, book_without_chapters),
        ];
        let mut wrong = Vec::new();
        for (case, (workbench, entry, with, without)) in cases.into_iter().enumerate() {
            let entry = entry.to_string();

            if !shown(with(), workbench).contains(&entry) {
                wrong.push(format!("case {case}: {entry} with the thing"));
            }
            if shown(without(), workbench).contains(&entry) {
                wrong.push(format!("case {case}: {entry} without the thing"));
            }
        }
        assert_eq!(wrong, Vec::<String>::new());
        assert!(shown(no_services(), Services).contains(&"Enter  open the row".to_string()));
        for model in [environment(), no_services()] {
            let enter_rows = shown(model, Services)
                .iter()
                .filter(|entry| entry.starts_with("Enter "))
                .count();
            assert_eq!(enter_rows, 1);
        }
    }

    #[test]
    fn the_overlay_does_not_follow_the_moment() {
        let names: Vec<&str> = nobs_core::status::SERVICES
            .iter()
            .map(|row| row.compose)
            .collect();
        let mut one = unlisted();
        let unknown = every_overlay(&mut one);
        one.apply(Update::Services(0, defined(&names), Ok(Vec::new())));
        let down = every_overlay(&mut one);
        one.apply(every_service_up(0));
        one.apply(Update::LabLogs(Err("refused".to_string())));
        let no_answer = every_overlay(&mut one);

        assert_eq!(one.reach(Service::Logs), Reach::NoAnswer);
        assert_eq!(down, unknown);
        assert_eq!(no_answer, unknown);

        let dir = fixture("book-lab");
        let located = locate(&dir, Some(&dir)).unwrap();
        let chapter = stacks(Some(&located), Vec::new()).unwrap().remove(0);
        let mut two = Model::new(Start {
            lab: Some(located),
            chooser: false,
            ..start(vec![chapter.clone(), chapter])
        });
        two.apply(every_service_up(0));
        two.apply(listing(1, Ok(Vec::new())));
        let at_a = every_overlay(&mut two);
        press(&mut two, 'e');
        press(&mut two, 'j');
        handle(&mut two, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let at_b = every_overlay(&mut two);

        assert_eq!(two.selected_stack(), 1);
        assert_eq!(at_b, at_a);

        let mut devices = environment();
        let first = every_overlay(&mut devices);
        press(&mut devices, 'j');
        let moved = every_overlay(&mut devices);
        filtered(&mut devices, "nothing-matches");
        let hidden = every_overlay(&mut devices);
        devices.apply(Update::Devices(Ok(Vec::new())));
        let empty = every_overlay(&mut devices);

        assert_eq!(moved, first);
        assert_eq!(hidden, first);
        assert_eq!(empty, first);
    }

    #[test]
    fn f_is_in_the_observability_overlay_only_with_a_logs_service() {
        let follow = "f  follow/pause logs".to_string();

        assert!(shown(only(Service::Logs), Workbench::Observability).contains(&follow));
        assert!(!shown(only(Service::Metrics), Workbench::Observability).contains(&follow));
    }

    struct Pinned {
        view: &'static str,
        build: fn() -> Model,
        key: KeyCode,
        modifiers: KeyModifiers,
        hint: &'static str,
        named: bool,
        acts: bool,
        size: (u16, u16),
        row: fn(&[String]) -> String,
    }

    fn last_row(rows: &[String]) -> String {
        rows.last().cloned().unwrap_or_default()
    }

    fn sonda_row(rows: &[String]) -> Option<String> {
        rows.iter()
            .find_map(|row| row.split_once("│ q quit"))
            .map(|(_, row)| format!("q quit{}", row.trim_end_matches('│').trim_end()))
    }

    fn pin(
        view: &'static str,
        build: fn() -> Model,
        key: KeyCode,
        hint: &'static str,
        named: bool,
        acts: bool,
    ) -> Pinned {
        Pinned {
            view,
            build,
            key,
            modifiers: KeyModifiers::NONE,
            hint,
            named,
            acts,
            size: (100, 30),
            row: last_row,
        }
    }

    fn stack_list(stacks: usize, services: usize) -> Model {
        let mut model = opened_among(many_stacks(stacks));
        model.apply(Update::Services(0, names(services), Ok(Vec::new())));
        if model.focus() != Focus::List {
            focus_tabs(&mut model);
        }
        assert_eq!(model.focus(), Focus::List);
        model
    }

    fn stack_tabs(services: usize) -> Model {
        let mut model = stack_list(1, services);
        focus_tabs(&mut model);
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Overview));
        model
    }

    fn pane_open(mut model: Model) -> Model {
        press(&mut model, 'o');
        assert!(model.run_pane());
        model
    }

    fn run_focused(lines: usize, up: bool) -> Model {
        let mut model = answered(&numbered(lines));
        focus_run(&mut model, 100, 30);
        settled(&mut model, 100, 30);
        if up {
            press(&mut model, 'k');
        }
        model
    }

    fn lines_pane() -> Model {
        let mut model = lab_bench(1);
        focus_tabs(&mut model);
        focus_tabs(&mut model);
        assert_eq!(model.focus(), Focus::Lines);
        model
    }

    fn long_lines_pane() -> Model {
        let mut model = lab_bench(1);
        press(&mut model, 'D');
        press(&mut model, 'y');
        model.apply(Update::ActionLine(REFUSAL.to_string()));
        model.apply(Update::ActionEnded(End::Exited(1)));
        model.apply(Update::Services(
            0,
            defined(&["grafana"]),
            Err("exit 1".to_string()),
        ));
        focus_tabs(&mut model);
        focus_tabs(&mut model);
        assert_eq!(model.focus(), Focus::Lines);
        model
    }

    fn two_lines() -> Model {
        services_log_of(vec!["one".to_string(), "two".to_string()])
    }

    fn one_line() -> Model {
        services_log_of(vec!["one".to_string()])
    }

    fn paused(mut model: Model) -> Model {
        press(&mut model, 'f');
        assert!(!model.logs_following());
        model
    }

    fn device_list(count: usize) -> Model {
        let mut model = devices_of(count);
        model.apply(Update::Alerts(Ok(Vec::new())));
        assert_eq!(model.focus(), Focus::List);
        model
    }

    fn lab_tab(tab: Tab) -> Model {
        let mut model = lab_devices_model();
        open_tab(&mut model, tab);
        if tab != Tab::Terminal {
            focus_tabs(&mut model);
        }
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, tab));
        model
    }

    fn popup_of(mut model: Model) -> Model {
        handle(
            &mut model,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        assert!(model.popup());
        model
    }

    fn config_differs(intended: &str) -> Model {
        let mut model = lab_devices_model();
        model.apply(Update::Intended(vec![(
            "nobs-t-srl1".to_string(),
            Ok(intended.to_string()),
            Some(Syntax::SrLinux),
        )]));
        press(&mut model, 'g');
        model.apply(Update::ActionLine("set / x y on".to_string()));
        model.apply(Update::ActionEnded(End::Exited(0)));
        open_tab(&mut model, Tab::Config);
        focus_tabs(&mut model);
        model
    }

    fn without_template() -> Model {
        let mut model = lab_devices_model();
        model.apply(Update::Intended(vec![(
            "nobs-t-srl1".to_string(),
            Err(nobs_core::intended::Failure::NoTemplate(
                "no template for kind srl".to_string(),
            )),
            Some(Syntax::SrLinux),
        )]));
        open_tab(&mut model, Tab::Config);
        focus_tabs(&mut model);
        assert!(!model.has_template());
        model
    }

    fn flappable() -> Model {
        let mut model = lab_devices_model();
        model.apply(Update::Nodes(Ok(vec![NodeRow {
            name: "nobs-t-srl1".to_string(),
            kind: "nokia_srlinux".to_string(),
            state: Some("running".to_string()),
        }])));
        open_tab(&mut model, Tab::Interfaces);
        focus_tabs(&mut model);
        model
    }

    fn typing() -> Model {
        let mut model = lab_devices_model();
        press(&mut model, 't');
        assert!(model.in_session());
        model
    }

    fn session(closed: bool) -> Model {
        session_after(closed, b"A:srl1# ")
    }

    fn long_session() -> Model {
        session_after(false, "line\r\n".repeat(60).as_bytes())
    }

    fn session_after(closed: bool, output: &[u8]) -> Model {
        let mut model = lab_devices_model();
        let id = handle(
            &mut model,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE),
        )
        .into_iter()
        .find_map(|command| match command {
            Command::TermOpen { id, .. } => Some(id),
            _ => None,
        })
        .unwrap();
        model.apply(Update::TermOutput(id, output.to_vec()));
        handle(
            &mut model,
            KeyEvent::new(KeyCode::Char(']'), KeyModifiers::CONTROL),
        );
        if closed {
            model.apply(Update::TermEnded(id, 0));
        }
        assert!(model.drawn_session().is_some());
        model
    }

    fn device_keys() -> Vec<Pinned> {
        use KeyCode::{Char, Enter, Esc, Tab as Next};
        let narrow = |pinned: Pinned| Pinned {
            size: (60, 15),
            ..pinned
        };
        vec![
            pin(
                "devices list",
                || device_list(1),
                Next,
                "Tab next tab",
                true,
                true,
            ),
            pin(
                "devices list, two devices",
                || device_list(2),
                Char('j'),
                "j/k move",
                true,
                true,
            ),
            pin(
                "devices list, one device and one alert row",
                || devices_of(1),
                Char('j'),
                "j/k move",
                true,
                true,
            ),
            pin(
                "devices list, one device",
                || device_list(1),
                Char('j'),
                "j/k move",
                false,
                false,
            ),
            pin(
                "devices list, the filter hides every device, one alert row",
                || {
                    let mut model = devices_of(1);
                    filtered(&mut model, "zz");
                    model
                },
                Char('j'),
                "j/k move",
                true,
                true,
            ),
            pin(
                "devices list",
                || device_list(1),
                Char('/'),
                "/ filter",
                true,
                true,
            ),
            pin(
                "devices list, one device",
                || device_list(1),
                Enter,
                "Enter open",
                true,
                true,
            ),
            pin(
                "devices list, the filter hides the device",
                || {
                    let mut model = device_list(1);
                    filtered(&mut model, "zz");
                    model
                },
                Enter,
                "Enter open",
                false,
                false,
            ),
            pin(
                "devices list, an alert row of no device",
                || moved(devices_of(1), 'j', 1),
                Enter,
                "Enter open",
                false,
                false,
            ),
            pin(
                "devices list",
                || device_list(1),
                Char('r'),
                "r refresh",
                true,
                true,
            ),
            pin(
                "devices list, a lab",
                lab_devices_model,
                Char('g'),
                "g fetch",
                true,
                true,
            ),
            pin(
                "devices list, a lab",
                lab_devices_model,
                Char('t'),
                "t terminal",
                true,
                true,
            ),
            pin(
                "devices list, an environment",
                || device_list(1),
                Char('t'),
                "t terminal",
                false,
                false,
            ),
            pin(
                "devices list, an environment",
                || device_list(1),
                Char('g'),
                "g fetch",
                false,
                false,
            ),
            pin(
                "devices list, a lab",
                lab_devices_model,
                Char('s'),
                "s run",
                true,
                true,
            ),
            pin(
                "devices list, an environment",
                || device_list(1),
                Char('s'),
                "s run",
                false,
                false,
            ),
            pin(
                "devices list, a lab",
                lab_devices_model,
                Char('G'),
                "G check all",
                true,
                true,
            ),
            pin(
                "devices list, an environment",
                || device_list(1),
                Char('G'),
                "G check all",
                false,
                false,
            ),
            pin(
                "devices list, a lab with an intended config",
                templated_lab,
                Char('P'),
                "P push",
                true,
                true,
            ),
            pin(
                "devices list, a lab with no intended config",
                lab_devices_model,
                Char('P'),
                "P push",
                false,
                false,
            ),
            pin(
                "devices list, a lab",
                lab_devices_model,
                Char('F'),
                "F flap",
                false,
                false,
            ),
            pin(
                "devices list, an environment",
                || device_list(1),
                Char('m'),
                "m maintenance",
                true,
                true,
            ),
            pin(
                "devices list, a lab",
                lab_devices_model,
                Char('m'),
                "m maintenance",
                false,
                false,
            ),
            pin(
                "devices overview",
                || sessions_of(1),
                Next,
                "Tab next tab",
                true,
                true,
            ),
            narrow(pin(
                "devices overview, longer than the pane",
                || sessions_of(12),
                Char('j'),
                "j/k move",
                true,
                true,
            )),
            pin(
                "devices overview, fits",
                || sessions_of(1),
                Char('j'),
                "j/k move",
                false,
                false,
            ),
            pin(
                "devices overview",
                || sessions_of(1),
                Char(']'),
                "[ ] tab",
                true,
                true,
            ),
            pin(
                "devices overview",
                || sessions_of(1),
                Esc,
                "Esc back",
                true,
                true,
            ),
            pin(
                "devices overview, run pane open",
                || pane_open(sessions_of(1)),
                Esc,
                "Esc back",
                false,
                true,
            ),
            pin(
                "devices overview, run pane open",
                || pane_open(sessions_of(1)),
                Esc,
                "Esc fold",
                true,
                true,
            ),
            pin(
                "devices overview, a lab",
                || lab_tab(Tab::Overview),
                Char('t'),
                "t terminal",
                true,
                true,
            ),
            pin(
                "devices overview, a lab",
                || lab_tab(Tab::Overview),
                Char('g'),
                "g fetch",
                true,
                true,
            ),
            pin(
                "devices interfaces, two",
                || interfaces_of(2),
                Char('j'),
                "j/k move",
                true,
                true,
            ),
            pin(
                "devices interfaces, one",
                || interfaces_of(1),
                Char('j'),
                "j/k move",
                false,
                false,
            ),
            pin(
                "devices interfaces, a lab",
                || lab_tab(Tab::Interfaces),
                Char('t'),
                "t terminal",
                true,
                true,
            ),
            pin(
                "devices interfaces, a lab node with a driver",
                flappable,
                Char('F'),
                "F flap",
                true,
                true,
            ),
            pin(
                "devices interfaces",
                || interfaces_of(1),
                Next,
                "Tab next tab",
                true,
                true,
            ),
            pin(
                "devices interfaces",
                || interfaces_of(1),
                Char(']'),
                "[ ] tab",
                true,
                true,
            ),
            pin(
                "devices interfaces",
                || interfaces_of(1),
                Esc,
                "Esc back",
                true,
                true,
            ),
            pin(
                "devices timeline, two entries",
                || timeline_of(2),
                Char('j'),
                "j/k move",
                true,
                true,
            ),
            pin(
                "devices timeline, one entry",
                || timeline_of(1),
                Char('j'),
                "j/k move",
                false,
                false,
            ),
            pin(
                "devices timeline, one entry",
                || timeline_of(1),
                Enter,
                "Enter full text",
                true,
                true,
            ),
            pin(
                "devices timeline, no entries",
                || timeline_of(0),
                Enter,
                "Enter full text",
                false,
                false,
            ),
            pin(
                "devices timeline",
                || timeline_of(0),
                Char('-'),
                "- + window",
                true,
                true,
            ),
            pin(
                "devices timeline",
                || timeline_of(0),
                Char(']'),
                "[ ] tab",
                true,
                true,
            ),
            pin(
                "devices timeline",
                || timeline_of(0),
                Esc,
                "Esc back",
                true,
                true,
            ),
            pin(
                "devices timeline, a lab",
                || lab_tab(Tab::Timeline),
                Char('t'),
                "t terminal",
                true,
                true,
            ),
            narrow(pin(
                "devices popup, longer than the box",
                boxed_entry,
                Char('j'),
                "j/k move",
                true,
                true,
            )),
            pin(
                "devices popup, fits",
                || popup_of(timeline_of(2)),
                Char('j'),
                "j/k move",
                false,
                false,
            ),
            pin(
                "devices popup",
                || popup_of(timeline_of(2)),
                Esc,
                "Esc close",
                true,
                true,
            ),
            pin(
                "devices timeline, run pane open",
                || pane_open(popup_of(timeline_of(2))),
                Esc,
                "Esc close",
                false,
                true,
            ),
            pin(
                "devices logs, following, two lines",
                || device_log_of(2),
                Char('j'),
                "j/k scroll",
                true,
                true,
            ),
            pin(
                "devices logs, following, one line",
                || device_log_of(1),
                Char('j'),
                "j/k scroll",
                false,
                false,
            ),
            pin(
                "devices logs, paused, one line",
                || {
                    let mut model = device_log_of(1);
                    press(&mut model, 'f');
                    model
                },
                Char('k'),
                "j/k scroll",
                false,
                false,
            ),
            pin(
                "devices logs, following",
                || device_log_of(2),
                Char('f'),
                "f pause",
                true,
                true,
            ),
            pin(
                "devices logs, following, no lines",
                || device_log_of(0),
                Char('f'),
                "f pause",
                false,
                false,
            ),
            pin(
                "devices logs, paused",
                || {
                    let mut model = device_log_of(2);
                    press(&mut model, 'f');
                    model
                },
                Char('f'),
                "f follow",
                true,
                true,
            ),
            pin(
                "devices logs",
                || device_log_of(2),
                Char('/'),
                "/ filter",
                true,
                true,
            ),
            pin(
                "devices logs",
                || device_log_of(2),
                Char(']'),
                "[ ] tab",
                true,
                true,
            ),
            pin(
                "devices logs",
                || device_log_of(2),
                Esc,
                "Esc back to list",
                true,
                true,
            ),
            pin(
                "devices logs, run pane open",
                || pane_open(device_log_of(2)),
                Esc,
                "Esc fold",
                true,
                true,
            ),
            pin(
                "devices logs, a lab",
                || lab_tab(Tab::Logs),
                Char('t'),
                "t terminal",
                true,
                true,
            ),
            pin(
                "devices config, two differences",
                || config_differs("set / a b on\nset / c d on\n"),
                Char('n'),
                "n N next/previous difference",
                true,
                true,
            ),
            pin(
                "devices config, one difference at the top",
                || config_differs("set / a b on\n"),
                Char('n'),
                "n N next/previous difference",
                false,
                false,
            ),
            pin(
                "devices config, intended",
                || config_differs("set / a b on\n"),
                Char('v'),
                "v running",
                true,
                true,
            ),
            pin(
                "devices config, running shown",
                || moved(config_differs("set / a b on\n"), 'v', 1),
                Char('v'),
                "v intended",
                true,
                true,
            ),
            pin(
                "devices config, no template",
                without_template,
                Char('v'),
                "v running",
                false,
                false,
            ),
            pin(
                "devices config, no template",
                without_template,
                Char('v'),
                "v intended",
                false,
                false,
            ),
            pin(
                "devices config, sixty lines",
                config_tab,
                Char('j'),
                "j/k scroll",
                true,
                true,
            ),
            pin(
                "devices config, nothing fetched",
                || lab_tab(Tab::Config),
                Char('j'),
                "j/k scroll",
                false,
                false,
            ),
            pin(
                "devices config",
                || lab_tab(Tab::Config),
                Char('/'),
                "/ filter",
                true,
                true,
            ),
            pin(
                "devices config",
                || lab_tab(Tab::Config),
                Char(']'),
                "[ ] tab",
                true,
                true,
            ),
            pin(
                "devices config",
                || lab_tab(Tab::Config),
                Esc,
                "Esc back to list",
                true,
                true,
            ),
            pin(
                "devices config",
                || lab_tab(Tab::Config),
                Char('t'),
                "t terminal",
                true,
                true,
            ),
            pin(
                "devices terminal, no session",
                || lab_tab(Tab::Terminal),
                Char('t'),
                "t type in the terminal",
                true,
                true,
            ),
            pin(
                "devices terminal, no session",
                || lab_tab(Tab::Terminal),
                Char(']'),
                "[ ] tab",
                true,
                true,
            ),
            pin(
                "devices terminal, a session",
                || session(false),
                Char('t'),
                "t type in the terminal",
                true,
                true,
            ),
            pin(
                "devices terminal, a session",
                || session(false),
                Char('c'),
                "c close session",
                true,
                true,
            ),
            pin(
                "devices terminal, a session",
                || session(false),
                Char(']'),
                "[ ] tab",
                true,
                true,
            ),
            pin(
                "devices terminal, session closed",
                || session(true),
                Char('t'),
                "t connect again",
                true,
                true,
            ),
            pin(
                "devices terminal, a session with lines above the screen",
                long_session,
                Char('k'),
                "j/k scroll",
                true,
                true,
            ),
            pin(
                "devices terminal, a session with nothing to scroll",
                || session(false),
                Char('k'),
                "j/k scroll",
                false,
                false,
            ),
            pin(
                "devices terminal, session closed",
                || session(true),
                Char(']'),
                "[ ] tab",
                true,
                true,
            ),
            pin(
                "devices terminal, the inventory has no device",
                || {
                    let mut model = lab_tab(Tab::Terminal);
                    model.apply(Update::Devices(Ok(Vec::new())));
                    model
                },
                Char('t'),
                "t type in the terminal",
                false,
                false,
            ),
            Pinned {
                modifiers: KeyModifiers::CONTROL,
                ..pin(
                    "devices terminal, typing",
                    typing,
                    Char(']'),
                    "Ctrl-] leave (session stays open)",
                    true,
                    true,
                )
            },
        ]
    }

    fn paused_lab(count: i64) -> Model {
        moved(lab_logs_of(count), 'f', 1)
    }

    fn one_metric() -> Model {
        let mut model = on_view(Tab::Metrics);
        "/srl1".chars().for_each(|key| press(&mut model, key));
        handle(
            &mut model,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        model
    }

    fn observability_keys() -> Vec<Pinned> {
        use KeyCode::{Char, Enter, Tab as Next};
        vec![
            pin(
                "observability logs, following, two lines",
                || lab_logs_of(2),
                Char('j'),
                "j/k move",
                true,
                true,
            ),
            pin(
                "observability logs, following, one line",
                || lab_logs_of(1),
                Char('j'),
                "j/k move",
                false,
                false,
            ),
            pin(
                "observability logs, paused, two lines",
                || paused_lab(2),
                Char('j'),
                "j/k move",
                true,
                true,
            ),
            pin(
                "observability logs, paused, one line",
                || paused_lab(1),
                Char('j'),
                "j/k move",
                false,
                false,
            ),
            pin(
                "observability logs, following",
                || lab_logs_of(2),
                Char('f'),
                "f pause",
                true,
                true,
            ),
            pin(
                "observability logs, following, no lines",
                || lab_logs_of(0),
                Char('f'),
                "f pause",
                false,
                false,
            ),
            pin(
                "observability logs, paused",
                || paused_lab(2),
                Char('f'),
                "f follow",
                true,
                true,
            ),
            pin(
                "observability logs, paused",
                || paused_lab(2),
                Char('/'),
                "/ filter",
                true,
                true,
            ),
            pin(
                "observability logs, no lines",
                || lab_logs_of(0),
                Char('/'),
                "/ filter",
                false,
                false,
            ),
            pin(
                "observability logs, paused on a lab device",
                || paused_lab(2),
                Enter,
                "Enter open the device",
                true,
                true,
            ),
            pin(
                "observability logs, following",
                || lab_logs_of(2),
                Enter,
                "Enter open the device",
                false,
                false,
            ),
            pin(
                "observability logs, following",
                || lab_logs_of(2),
                Char(']'),
                "[ ] view",
                true,
                true,
            ),
            pin(
                "observability logs, paused",
                || paused_lab(2),
                Char(']'),
                "[ ] view",
                true,
                true,
            ),
            pin(
                "observability logs, paused",
                || paused_lab(2),
                Char('r'),
                "r refresh",
                true,
                true,
            ),
            pin(
                "observability logs, no run pane",
                || lab_logs_of(2),
                Next,
                "Tab next view",
                true,
                true,
            ),
            pin(
                "observability alerts, two alerts",
                || moved(alerts_of(2), '3', 1),
                Char('j'),
                "j/k move",
                true,
                true,
            ),
            pin(
                "observability alerts, one alert",
                || moved(alerts_of(1), '3', 1),
                Char('j'),
                "j/k move",
                false,
                false,
            ),
            pin(
                "observability alerts, one alert",
                || moved(alerts_of(1), '3', 1),
                Char('/'),
                "/ filter",
                true,
                true,
            ),
            pin(
                "observability alerts, no alerts",
                || moved(alerts_of(0), '3', 1),
                Char('/'),
                "/ filter",
                false,
                false,
            ),
            pin(
                "observability alerts, one alert of a lab device",
                || moved(alerts_of(1), '3', 1),
                Enter,
                "Enter open the device",
                true,
                true,
            ),
            pin(
                "observability alerts, no alerts",
                || moved(alerts_of(0), '3', 1),
                Enter,
                "Enter open the device",
                false,
                false,
            ),
            pin(
                "observability alerts",
                || moved(alerts_of(1), '3', 1),
                Char(']'),
                "[ ] view",
                true,
                true,
            ),
            pin(
                "observability alerts",
                || moved(alerts_of(1), '3', 1),
                Char('r'),
                "r refresh",
                true,
                true,
            ),
            pin(
                "observability metrics, two devices",
                || on_view(Tab::Metrics),
                Char('j'),
                "j/k move",
                true,
                true,
            ),
            pin(
                "observability metrics, the filter leaves one device",
                one_metric,
                Char('j'),
                "j/k move",
                false,
                false,
            ),
            pin(
                "observability metrics",
                || on_view(Tab::Metrics),
                Char('/'),
                "/ filter",
                true,
                true,
            ),
            pin(
                "observability metrics",
                || on_view(Tab::Metrics),
                Enter,
                "Enter open the device",
                true,
                true,
            ),
            pin(
                "observability metrics",
                || on_view(Tab::Metrics),
                Char(']'),
                "[ ] view",
                true,
                true,
            ),
            pin(
                "observability metrics",
                || on_view(Tab::Metrics),
                Char('r'),
                "r refresh",
                true,
                true,
            ),
            pin(
                "observability metrics, no devices",
                metrics_without_devices,
                Char('/'),
                "/ filter",
                false,
                false,
            ),
            pin(
                "observability metrics, no devices",
                metrics_without_devices,
                Enter,
                "Enter open the device",
                false,
                false,
            ),
            pin(
                "observability alerts, run pane open",
                || moved(moved(alerts_of(1), 'o', 1), '3', 1),
                Next,
                "Tab next view",
                true,
                true,
            ),
            pin(
                "devices timeline, popup open, a lab",
                lab_popup,
                Char('t'),
                "t terminal",
                false,
                true,
            ),
        ]
    }

    fn lab_popup() -> Model {
        let mut model = lab_devices_model();
        model.apply(every_service_up(0));
        model.apply(Update::Alerts(Ok(vec![alert(
            "nobs-t-srl1",
            "a00",
            "2026-11-09T13:59:00Z",
        )])));
        handle(
            &mut model,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        while model.tab() != Tab::Timeline {
            press(&mut model, ']');
        }
        popup_of(model)
    }

    fn chooser_of_three() -> Model {
        Model::new(start(many_stacks(3)))
    }

    fn metrics_without_devices() -> Model {
        let mut model = moved(opened("a"), '3', 1);
        while model.tab() != Tab::Metrics {
            press(&mut model, ']');
        }
        model
    }

    fn sonda_row_keys() -> Vec<Pinned> {
        use KeyCode::Char;
        let row = |pinned: Pinned| Pinned {
            row: |rows| sonda_row(rows).unwrap_or_default(),
            ..pinned
        };
        vec![
            pin(
                "sonda row, two scenarios",
                || sonda_of(2),
                Char('j'),
                "j/k select",
                true,
                true,
            ),
            pin(
                "sonda row, one scenario",
                || sonda_of(1),
                Char('j'),
                "j/k select",
                false,
                false,
            ),
            pin(
                "sonda row, one scenario",
                || sonda_of(1),
                Char('d'),
                "d delete",
                true,
                true,
            ),
            pin(
                "sonda row, no scenarios",
                || sonda_of(0),
                Char('d'),
                "d delete",
                false,
                false,
            ),
            pin("sonda row", || sonda_of(1), Char('n'), "n load", true, true),
            pin(
                "sonda row",
                || sonda_of(1),
                Char('r'),
                "r refresh",
                true,
                true,
            ),
            pin("sonda row", || sonda_of(1), Char('q'), "q quit", true, true),
        ]
        .into_iter()
        .map(row)
        .collect()
    }

    fn overlay_keys() -> Vec<Pinned> {
        use KeyCode::{Char, Esc};
        let open = || moved(devices_bench(), '?', 2);
        let narrow = |pinned: Pinned| Pinned {
            size: (60, 15),
            ..pinned
        };
        vec![
            narrow(pin(
                "overlay, list longer than the box",
                open,
                Char('j'),
                "j/k more",
                true,
                true,
            )),
            pin(
                "overlay, list fits",
                open,
                Char('j'),
                "j/k more",
                false,
                false,
            ),
            narrow(pin(
                "overlay, list longer than the box",
                open,
                Char('?'),
                "? close",
                true,
                true,
            )),
            pin("overlay, list fits", open, Esc, "Esc close", true, true),
        ]
    }

    fn pinned_keys() -> Vec<Pinned> {
        use KeyCode::{Char, Enter, Esc, Tab as Next};
        device_keys()
            .into_iter()
            .chain(observability_keys())
            .chain(sonda_row_keys())
            .chain(overlay_keys())
            .chain(vec![
                pin(
                    "sonda details, longer than the pane",
                    long_details,
                    Char('j'),
                    "j/k move",
                    true,
                    true,
                ),
                pin(
                    "sonda details, the details fit",
                    || {
                        tabbed(
                            sonda_details(r#"{"state":"running"}"#, r#"{"name":"cpu"}"#),
                            1,
                        )
                    },
                    Char('j'),
                    "j/k move",
                    false,
                    false,
                ),
                pin(
                    "sonda details",
                    long_details,
                    Next,
                    "Tab next tab",
                    true,
                    true,
                ),
                pin(
                    "sonda details",
                    long_details,
                    Char(']'),
                    "[ ] tab",
                    true,
                    true,
                ),
                pin("sonda details", long_details, Esc, "Esc back", true, true),
                pin(
                    "run, output longer than the pane",
                    || run_focused(40, false),
                    Char('k'),
                    "j/k scroll",
                    true,
                    true,
                ),
                pin(
                    "run, output fits",
                    || run_focused(3, false),
                    Char('k'),
                    "j/k scroll",
                    false,
                    false,
                ),
                pin(
                    "run, moved up",
                    || run_focused(40, true),
                    Char('f'),
                    "f follow",
                    true,
                    true,
                ),
                pin(
                    "run, at the newest line",
                    || run_focused(40, false),
                    Char('f'),
                    "f follow",
                    false,
                    false,
                ),
                pin(
                    "run",
                    || run_focused(3, false),
                    Next,
                    "Tab focus",
                    false,
                    false,
                ),
                pin("run", || run_focused(3, false), Esc, "Esc fold", true, true),
                pin(
                    "lab chapters, two chapters",
                    || lab_bench(2),
                    Char('k'),
                    "j/k move",
                    true,
                    true,
                ),
                pin(
                    "lab chapters, one chapter",
                    || lab_bench(1),
                    Char('j'),
                    "j/k move",
                    false,
                    false,
                ),
                pin(
                    "lab nodes, two nodes",
                    || nodes_of(2),
                    Char('j'),
                    "j/k move",
                    true,
                    true,
                ),
                pin(
                    "lab nodes, one node",
                    || nodes_of(1),
                    Char('j'),
                    "j/k move",
                    false,
                    false,
                ),
                Pinned {
                    size: (60, 15),
                    ..pin(
                        "lab lines, text longer than the pane",
                        long_lines_pane,
                        Char('j'),
                        "j/k move",
                        true,
                        true,
                    )
                },
                pin(
                    "lab lines, text fits",
                    lines_pane,
                    Char('j'),
                    "j/k move",
                    false,
                    false,
                ),
                pin("lab", || lab_bench(1), Next, "Tab focus", true, true),
                pin("lab", || lab_bench(1), Char('r'), "r refresh", true, true),
                pin("lab", || lab_bench(1), Char('o'), "o pane", true, true),
                pin("lab", || lab_bench(1), Char('D'), "D deploy", true, true),
                pin("lab", || lab_bench(1), Char('X'), "X destroy", true, true),
                pin("lab", || lab_bench(1), Char('P'), "P purge", true, true),
                pin("lab", || lab_bench(1), Char('R'), "R prepare", true, true),
                pin("lab", || lab_bench(1), Char('U'), "U update", true, true),
                pin("lab", || lab_bench(1), Char('B'), "B rebuild", true, true),
                pin("lab", || lab_bench(1), Char('S'), "S show", true, true),
                pin(
                    "chooser",
                    chooser_of_three,
                    Char('j'),
                    "j/k select",
                    true,
                    true,
                ),
                pin("chooser", chooser_of_three, Enter, "Enter open", true, true),
                pin("chooser", chooser_of_three, Char('q'), "q quit", true, true),
                pin(
                    "services list, two services",
                    || stack_list(1, 2),
                    Char('j'),
                    "j/k move",
                    true,
                    true,
                ),
                pin(
                    "services list, one service",
                    || stack_list(1, 1),
                    Char('j'),
                    "j/k move",
                    false,
                    false,
                ),
                pin(
                    "services list, a stack with services",
                    || stack_list(1, 1),
                    Enter,
                    "Enter open",
                    true,
                    true,
                ),
                pin(
                    "services list, no services",
                    || stack_list(1, 0),
                    Enter,
                    "Enter open",
                    true,
                    true,
                ),
                pin(
                    "services list",
                    || stack_list(1, 1),
                    Next,
                    "Tab next tab",
                    true,
                    true,
                ),
                pin(
                    "services list, no services",
                    || stack_list(1, 0),
                    Next,
                    "Tab next tab",
                    false,
                    false,
                ),
                pin(
                    "services list",
                    || stack_list(1, 1),
                    Char('/'),
                    "/ filter",
                    false,
                    false,
                ),
                pin(
                    "services list",
                    || stack_list(1, 1),
                    Char('e'),
                    "e environments",
                    true,
                    true,
                ),
                pin(
                    "services list",
                    || stack_list(1, 1),
                    Char('r'),
                    "r refresh",
                    true,
                    true,
                ),
                pin(
                    "services list",
                    || stack_list(1, 1),
                    Char('u'),
                    "u up",
                    true,
                    true,
                ),
                pin(
                    "services tabs, two services",
                    || stack_tabs(2),
                    Char('j'),
                    "j/k move",
                    true,
                    true,
                ),
                pin(
                    "services tabs, one service",
                    || stack_tabs(1),
                    Char('j'),
                    "j/k move",
                    false,
                    false,
                ),
                pin(
                    "services tabs, one service",
                    || stack_tabs(1),
                    Enter,
                    "Enter logs",
                    true,
                    true,
                ),
                pin(
                    "services tabs, no services",
                    || stack_tabs(0),
                    Enter,
                    "Enter logs",
                    false,
                    false,
                ),
                pin(
                    "services tabs",
                    || stack_tabs(1),
                    Next,
                    "Tab next tab",
                    true,
                    true,
                ),
                pin(
                    "services tabs",
                    || stack_tabs(1),
                    Char(']'),
                    "[ ] tab",
                    true,
                    true,
                ),
                pin(
                    "services tabs",
                    || stack_tabs(1),
                    Esc,
                    "Esc back",
                    true,
                    true,
                ),
                pin(
                    "services tabs, run pane open",
                    || pane_open(stack_tabs(1)),
                    Esc,
                    "Esc back",
                    false,
                    true,
                ),
                pin(
                    "services tabs, run pane open",
                    || pane_open(stack_tabs(1)),
                    Esc,
                    "Esc fold",
                    true,
                    true,
                ),
                pin(
                    "services tabs",
                    || stack_tabs(1),
                    Char('u'),
                    "u up",
                    true,
                    true,
                ),
                pin(
                    "services logs, following, two lines",
                    two_lines,
                    Char('k'),
                    "j/k scroll",
                    true,
                    true,
                ),
                pin(
                    "services logs, following, one line",
                    one_line,
                    Char('k'),
                    "j/k scroll",
                    false,
                    false,
                ),
                pin(
                    "services logs, paused, two lines",
                    || paused(two_lines()),
                    Char('k'),
                    "j/k scroll",
                    true,
                    true,
                ),
                pin(
                    "services logs, paused, one line",
                    || paused(one_line()),
                    Char('k'),
                    "j/k scroll",
                    false,
                    false,
                ),
                pin(
                    "services logs, following",
                    two_lines,
                    Char('f'),
                    "f pause",
                    true,
                    true,
                ),
                pin(
                    "services logs, following, no lines",
                    || services_log_of(Vec::new()),
                    Char('f'),
                    "f pause",
                    false,
                    false,
                ),
                pin(
                    "services logs, paused",
                    || paused(two_lines()),
                    Char('f'),
                    "f follow",
                    true,
                    true,
                ),
                pin(
                    "services logs",
                    two_lines,
                    Char('/'),
                    "/ filter",
                    true,
                    true,
                ),
                pin("services logs", two_lines, Char(']'), "[ ] tab", true, true),
                pin(
                    "services logs",
                    two_lines,
                    Esc,
                    "Esc back to list",
                    true,
                    true,
                ),
                pin(
                    "services logs, run pane open",
                    || pane_open(two_lines()),
                    Esc,
                    "Esc back to list",
                    false,
                    true,
                ),
                pin(
                    "services logs, run pane open",
                    || pane_open(two_lines()),
                    Esc,
                    "Esc fold",
                    true,
                    true,
                ),
                pin(
                    "services sonda",
                    || sonda_of(1),
                    Next,
                    "Tab next tab",
                    true,
                    true,
                ),
                pin(
                    "services sonda",
                    || sonda_of(1),
                    Enter,
                    "Enter details",
                    true,
                    true,
                ),
                pin(
                    "services sonda",
                    || sonda_of(1),
                    Char(']'),
                    "[ ] tab",
                    true,
                    true,
                ),
                pin(
                    "services sonda",
                    || sonda_of(1),
                    Esc,
                    "Esc back",
                    true,
                    true,
                ),
            ])
            .collect()
    }

    #[test]
    fn the_open_overlay_names_only_its_own_keys_and_the_line_behind_comes_back_when_it_closes() {
        for (width, height, open) in [
            (60, 15, " j/k more  ? close  Esc close"),
            (100, 30, " ? close  Esc close"),
        ] {
            for close in [KeyCode::Char('?'), KeyCode::Esc] {
                let mut model = devices_bench();
                let line = |model: &mut Model| {
                    looped(model, Rect::new(0, 0, width, height));
                    last_row(&settled(model, width, height))
                };
                let behind = line(&mut model);
                press(&mut model, '?');
                press(&mut model, '?');
                let opened = line(&mut model);
                handle(&mut model, KeyEvent::new(close, KeyModifiers::NONE));

                assert_eq!(opened.trim_end(), open, "{width}x{height}");
                assert_eq!(line(&mut model), behind, "{width}x{height} {close:?}");
            }
        }
    }

    fn names_hint(line: &str, hint: &str) -> bool {
        line.split("  ").any(|shown| shown.trim() == hint)
    }

    #[test]
    fn a_key_of_the_view_is_named_exactly_when_its_press_does_something() {
        for case in pinned_keys() {
            let (width, height) = case.size;
            let frame = |model: &mut Model| {
                looped(model, Rect::new(0, 0, width, height));
                settled_buffer(model, width, height)
            };
            let mut model = (case.build)();
            let before = frame(&mut model);
            let line = (case.row)(&rows_of(&before));
            let commands = handle(&mut model, KeyEvent::new(case.key, case.modifiers));
            model.clear_notice();
            let acted =
                !commands.is_empty() || model.take_pick().is_some() || frame(&mut model) != before;
            let named = names_hint(&line, case.hint);
            assert_eq!(
                (named && !case.named, named && !acted, acted),
                (false, false, case.acts),
                "{}: {}\n{}",
                case.view,
                case.hint,
                rows_of(&before).join("\n")
            );
        }
    }

    fn hint_keys(hint: &str) -> Vec<KeyEvent> {
        let mut keys = Vec::new();
        for token in hint.split_whitespace() {
            let letters: Vec<char> = token.chars().collect();
            match (token, letters.as_slice()) {
                ("Tab", _) => keys.push(KeyCode::Tab),
                ("Enter", _) => keys.push(KeyCode::Enter),
                ("Esc", _) => keys.push(KeyCode::Esc),
                ("Ctrl-]", _) => {
                    return vec![KeyEvent::new(KeyCode::Char(']'), KeyModifiers::CONTROL)];
                }
                (_, [one]) => keys.push(KeyCode::Char(*one)),
                (_, [one, '/', other]) => {
                    keys.extend([KeyCode::Char(*one), KeyCode::Char(*other)]);
                }
                _ => break,
            }
        }
        assert!(!keys.is_empty(), "no key in the hint {hint:?}");
        keys.into_iter()
            .map(|key| KeyEvent::new(key, KeyModifiers::NONE))
            .collect()
    }

    fn painted_buffer(model: &mut Model, (width, height): (u16, u16)) -> Buffer {
        looped(model, Rect::new(0, 0, width, height));
        model.tick(model.now(), UNIX_EPOCH, (width, height));
        crate::measure(model, Rect::new(0, 0, width, height));
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, model)).unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn every_hint_of_the_line_names_a_key_whose_press_does_something() {
        let mut walked = Vec::new();
        for case in pinned_keys() {
            let state = (case.build as usize, case.size, case.row as usize);
            if walked.contains(&state) {
                continue;
            }
            walked.push(state);
            let mut shown = (case.build)();
            let rows = settled_rows(&mut shown, case.size);
            let line = (case.row)(&rows);
            for hint in line
                .split("  ")
                .map(str::trim)
                .filter(|hint| !hint.is_empty())
            {
                let acts = hint_keys(hint).into_iter().any(|key| {
                    let mut model = (case.build)();
                    let before = painted_buffer(&mut model, case.size);
                    let commands = handle(&mut model, key);
                    model.clear_notice();
                    !commands.is_empty()
                        || model.take_pick().is_some()
                        || painted_buffer(&mut model, case.size) != before
                });
                assert!(acts, "{}: {hint} does nothing\n{line}", case.view);
            }
        }
    }

    pub(crate) fn compared_states() -> Vec<Scene> {
        let mut seen = Vec::new();
        let flap: fn() -> Model = || moved(flappable(), 'F', 1);
        let asked_to_close: fn() -> Model = || moved(session(false), 'q', 1);
        let pushed: fn() -> Model = || moved(config_differs("set / a b on\n"), 'P', 1);
        pinned_keys()
            .into_iter()
            .map(|case| (case.view, case.build, case.size))
            .chain([
                ("a flap form", flap, (100, 30)),
                ("quit asked with a session", asked_to_close, (100, 30)),
                ("a push asked", pushed, (100, 30)),
            ])
            .filter(|(_, build, size)| {
                let state = (*build as usize, *size);
                let new = !seen.contains(&state);
                seen.push(state);
                new
            })
            .map(|(name, build, size)| Scene {
                name: name.to_string(),
                build: Box::new(build),
                size,
            })
            .chain(more_states())
            .collect()
    }

    const WIDE_LETTERS: u32 = 0x4e00;

    fn wide_name(name: &str) -> String {
        name.chars()
            .map(|letter| match letter.is_ascii_alphanumeric() {
                true => char::from_u32(WIDE_LETTERS + u32::from(letter)).unwrap(),
                false => letter,
            })
            .collect()
    }

    fn doubled_name(name: &str) -> String {
        name.chars()
            .flat_map(|letter| vec![letter; 1 + usize::from(letter.is_ascii_alphanumeric())])
            .collect()
    }

    fn same_but_for_the_names(wide: &Buffer, plain: &Buffer, y: u16) -> bool {
        let row = |buffer: &Buffer| -> Vec<String> {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect()
        };
        let (mut wide, mut plain) = (row(wide), row(plain));
        for x in 1..wide.len() {
            let before = wide[x - 1].clone();
            let letter = before.chars().next().map_or(0, u32::from);
            if (WIDE_LETTERS..WIDE_LETTERS + 128).contains(&letter) {
                let letter = char::from_u32(letter - WIDE_LETTERS).unwrap();
                wide[x - 1] = letter.to_string();
                wide[x] = letter.to_string();
            } else if before == "…" && plain[x - 1] != "…" && plain[x] == "…" {
                plain[x - 1] = before;
                plain[x] = wide[x].clone();
            }
        }
        wide == plain
    }

    #[test]
    fn a_frame_with_wide_names_is_the_frame_with_plain_names_of_the_same_width() {
        let mut reached = Vec::new();
        let mut wrong = Vec::new();
        let mut unseen = vec![
            "nobs-t-one",
            "srl1",
            "alertmanager",
            "nobs-t-packt",
            "ch1",
            "nokia_srlinux",
            "cpu",
            "lab",
            "edge",
        ];
        for state in compared_states() {
            for (width, height) in [state.size, (150, 40)] {
                let draw = |name| {
                    let mut model = (state.build)();
                    rename(&mut model, name);
                    let buffer = painted_buffer(&mut model, (width, height));
                    (buffer, Place::of(&model) as usize)
                };
                let (wide, place) = draw(wide_name);
                let (plain, _) = draw(doubled_name);
                reached.push(place);
                let screen = rows_of(&plain).join("\n");
                unseen.retain(|name| !screen.contains(&doubled_name(name)));
                let differs = (0..height).find(|y| !same_but_for_the_names(&wide, &plain, *y));
                if let Some(y) = differs.map(usize::from) {
                    let rows = [&wide, &plain].map(|buffer| rows_of(buffer)[y].clone());
                    wrong.push(format!(
                        "{} {width}x{height}\n{}",
                        state.name,
                        rows.join("\n")
                    ));
                }
            }
        }
        reached.sort_unstable();
        reached.dedup();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        assert_eq!(unseen, [""; 0]);
        assert!(reached.into_iter().eq(0..=Place::Terminal as usize));
    }

    #[test]
    fn a_wide_name_leaves_the_logs_tab_line_before_it_covers_a_tab() {
        let builds: [fn() -> Model; 2] = [|| device_log_of(1), || services_log_of(forty_lines())];
        for (build, width) in builds
            .into_iter()
            .flat_map(|build| (60..=150).map(move |width| (build, width)))
        {
            let draw = |name| {
                let mut model = build();
                rename(&mut model, doubled_name);
                rename(&mut model, name);
                painted_buffer(&mut model, (width, 30))
            };
            let (wide, plain) = (draw(wide_name), draw(doubled_name));
            let differs = (0..30).find(|y| !same_but_for_the_names(&wide, &plain, *y));
            assert_eq!(differs, None, "{width}: {:#?}", rows_of(&wide));
        }
    }

    #[test]
    fn a_wide_title_of_the_separator_is_never_covered_by_the_mark_of_the_rows() {
        let window = Some((0, 1, 3));

        let rows = painted(11, 1, |frame| {
            separator_line(frame, frame.area(), "日本", window, Style::new());
        });

        assert_eq!(rows, ["├ 日 本  ───┤"]);
    }

    #[test]
    fn a_line_of_whole_parts_or_hints_holds_no_wide_part_that_does_not_fit() {
        let part = |text: &str| vec![(text.to_string(), Style::new())];
        let hints = ["日本", "ab"].map(String::from);

        let parts = whole_parts(vec![part("日本"), part("ab")], "   ", 8);

        assert_eq!(parts.to_string(), "日本 …");
        assert_eq!(whole_hints(&hints, 8, theme()).to_string(), " 日本");
        assert_eq!(whole_hints(&hints, 4, theme()).to_string(), "");
    }

    #[test]
    fn a_wide_session_state_takes_the_room_of_the_family() {
        let session = Session {
            peer: "p".to_string(),
            afi_safi: Some("evpn".to_string()),
            expected_state: Some("日本".to_string()),
            remote_as: None,
            expected_prefixes: None,
            reason: None,
        };
        let states = [(session, "日本日本".to_string())];

        let row = |width: usize| session_lines(&states, "BGP", width, theme())[1].to_string();

        assert!(row(34).contains("evpn"), "{}", row(34));
        assert!(!row(33).contains("evpn"), "{}", row(33));
        assert!(row(33).contains("expected 日本"), "{}", row(33));
    }

    fn lines_of_sessions(words: [&str; 3], width: usize) -> Vec<Line<'static>> {
        let states: Vec<(Session, String)> = devices_bench().devices()[0]
            .sessions
            .iter()
            .cloned()
            .zip(words.map(String::from))
            .collect();
        session_lines(&states, "BGP sessions", width, theme())
    }

    #[test]
    fn the_session_line_counts_the_sessions_not_read_apart_from_the_down_ones() {
        let no_answer = "BGP sessions   3 intended   3 ?";
        let no_value = "BGP sessions   3 intended   3 —";
        let cut = "BGP sessions   3 intended   1 — …";
        let two_up = "BGP sessions   3 intended   1 —   2 established";
        let one_down = "BGP sessions   3 intended   1 —   1 down …";
        let cases = [
            (["?", "?", "?"], [no_answer; 3]),
            (["—", "—", "—"], [no_value; 3]),
            (["—", "up", "up"], [cut, two_up, two_up]),
            (["—", "idle", "up"], [cut, one_down, one_down]),
        ];

        for (words, shown) in cases {
            let lines = [34, 54, 55].map(|width| lines_of_sessions(words, width)[0].to_string());
            assert_eq!(lines, shown, "{words:?}");
        }
        let line = |words| lines_of_sessions(words, 56)[0].to_string();
        assert_eq!(
            line(["—", "idle", "up"]),
            "BGP sessions   3 intended   1 —   1 down   1 established"
        );
        assert_eq!(
            line(["—", "idle", "idle"]),
            "BGP sessions   3 intended   1 —   2 down"
        );
        let part = lines_of_sessions(["?", "?", "?"], 55)[0].spans[4].clone();
        assert_eq!(part, Span::styled("3 ?", theme().dim()));
    }

    #[test]
    fn a_session_line_with_every_session_read_shows_the_established_and_the_down_ones() {
        let line = |words| lines_of_sessions(words, 55)[0].to_string();

        assert_eq!(
            line(["up", "up", "up"]),
            "BGP sessions   3 intended   3 established   0 down"
        );
        assert_eq!(
            line(["down", "down", "down"]),
            "BGP sessions   3 intended   0 established   3 down"
        );
        assert_eq!(
            line(["unknown", "up", "up"]),
            "BGP sessions   3 intended   2 established   1 down"
        );
    }

    #[test]
    fn a_session_that_was_not_read_has_no_red_row_and_no_expected_note() {
        for word in ["?", "—"] {
            let lines = lines_of_sessions([word, "up", "up"], 55);

            let row = lines[1].to_string();
            assert!(row.ends_with(word), "{row}");
            assert_eq!(lines[1].style, Style::new(), "{row}");
        }
    }

    #[test]
    fn a_session_that_is_down_has_a_red_row_and_counts_in_the_down_part() {
        let lines = lines_of_sessions(["down", "up", "up"], 55);

        assert_eq!(
            lines[0].to_string(),
            "BGP sessions   3 intended   2 established   1 down"
        );
        assert_eq!(lines[0].spans[6], Span::styled("1 down", theme().bad()));
        let row = lines[1].to_string();
        assert!(row.contains("down  expected established"), "{row}");
        assert_eq!(lines[1].style, theme().attention(Role::Bad), "{row}");
    }

    #[test]
    fn without_any_answer_of_the_metrics_service_the_overview_has_no_bgp_block() {
        let mut model = unanswered(devices_model(environment_located("infrahub")));

        let screen = drawn(&mut model, 100, 30).join("\n");

        assert!(screen.contains("│ Graphs "), "{screen}");
        assert!(!screen.contains("intended"), "{screen}");
        assert!(!screen.contains("10.1.2.2"), "{screen}");
    }

    fn unanswered(mut model: Model) -> Model {
        let refused = || "refused".to_string();
        for update in [
            Update::Devices(Err(refused())),
            Update::Metrics(Err(refused())),
            Update::Alerts(Err(refused())),
            Update::DeviceLogs("srl1".to_string(), Err(refused())),
            Update::FlowRuns(Err(refused())),
            Update::Logs(0, "grafana".to_string(), Err(refused())),
            Update::Sonda(data::Update {
                at: Instant::now(),
                list: Err(refused()),
                selected: None,
            }),
        ] {
            model.apply(update);
        }
        model
    }

    fn stopped(mut model: Model) -> Model {
        for service in &SERVICES {
            model.apply(Update::Stopped(service.word.to_string()));
        }
        model
    }

    fn noticed_states() -> impl Iterator<Item = Scene> {
        let states: [(&str, Build, (u16, u16)); 23] = [
            ("devices, the alerts box", look_alike_box, (100, 30)),
            ("device timeline", look_alike_timeline, (100, 30)),
            (
                "device timeline, no room for a row",
                timeline_without_room,
                (60, 15),
            ),
            (
                "device interfaces, names cut to the same text",
                || with_an_error_and_the_run_pane(look_alike_interfaces()),
                (60, 15),
            ),
            (
                "lab, chapters cut to the same text",
                || with_an_error_and_the_run_pane(look_alike_chapters()),
                (60, 15),
            ),
            (
                "lab, nodes cut to the same text",
                || with_an_error_and_the_run_pane(look_alike_nodes()),
                (60, 15),
            ),
            (
                "device timeline, no devices",
                || without_devices(boxed_entry()),
                (60, 15),
            ),
            (
                "device logs, paused, no devices",
                || without_devices(moved(device_log_of(40), 'j', 4)),
                (100, 30),
            ),
            (
                "observability alerts, a title without room for the mark",
                || moved(moved(look_alike_alerts(&"x".repeat(88)), '3', 1), 'j', 28),
                (100, 30),
            ),
            (
                "observability logs, following, no answer, 60x15",
                || unanswered(lab_logs_of(5)),
                (60, 15),
            ),
            (
                "observability logs, paused, no answer, 60x15",
                || unanswered(paused_lab(5)),
                (60, 15),
            ),
            (
                "observability logs, paused, no answer, 100x30",
                || unanswered(paused_lab(5)),
                (100, 30),
            ),
            (
                "device logs, following, no answer",
                || unanswered(device_log_of(40)),
                (60, 15),
            ),
            (
                "device logs, paused, no answer",
                || unanswered(moved(device_log_of(40), 'j', 4)),
                (100, 30),
            ),
            (
                "device logs, stopped",
                || stopped(device_log_of(40)),
                (100, 30),
            ),
            (
                "services logs, paused, no answer",
                || unanswered(moved(services_log_of(forty_lines()), 'k', 4)),
                (60, 15),
            ),
            (
                "observability alerts, no answer",
                || unanswered(moved(moved(alerts_of(5), '3', 1), 'j', 2)),
                (60, 15),
            ),
            (
                "observability metrics, no answer",
                || unanswered(on_view(Tab::Metrics)),
                (60, 15),
            ),
            (
                "device timeline, popup open, no answer",
                || unanswered(boxed_entry()),
                (60, 15),
            ),
            (
                "device overview, no answer",
                || unanswered(moved(sessions_of(12), 'j', 3)),
                (60, 15),
            ),
            (
                "device interfaces, no answer",
                || unanswered(moved(interfaces_of(30), 'j', 3)),
                (60, 15),
            ),
            (
                "devices, on an alert, stopped",
                || stopped(alerts_of(5)),
                (100, 30),
            ),
            (
                "sonda, no answer",
                || unanswered(moved(sonda_of(3), 'j', 1)),
                (60, 15),
            ),
        ];
        let states = states.map(|(name, build, size)| Scene {
            name: name.to_string(),
            build: Box::new(build),
            size,
        });
        compared_states().into_iter().chain(states)
    }

    type Presses = (
        &'static str,
        &'static [&'static str],
        &'static [RangeInclusive<usize>],
    );

    type Exception = (&'static str, (u16, u16), &'static [Presses], &'static str);

    const EXCEPTIONS: &[Exception] = &[
        (
            "devices, the alerts box",
            (100, 30),
            &[
                ("alone", &["j", "k", "Down", "Up"], &[1..=1]),
                (
                    "pair",
                    &["j", "Down"],
                    &[1..=4, 6..=11, 13..=18, 20..=24, 26..=29],
                ),
                (
                    "pair",
                    &["k", "Up"],
                    &[31..=34, 36..=40, 42..=47, 49..=54, 56..=60, 62..=64],
                ),
                ("pair", &["PageDown"], &[2..=2, 6..=6]),
                ("pair", &["PageUp"], &[9..=9, 13..=13]),
                ("sixty", &["j"], &[1..=2, 31..=31, 38..=38]),
                ("sixty", &["k"], &[3..=3, 34..=34, 39..=39]),
                ("sixty", &["Down"], &[4..=4]),
                ("sixty", &["Up"], &[6..=6]),
            ],
            "the cursor moves between two alerts that look the same",
        ),
        (
            "device timeline",
            (100, 30),
            &[
                ("alone", &["j", "Down"], &[1..=1]),
                (
                    "pair",
                    &["j", "Down"],
                    &[1..=1, 3..=3, 5..=5, 7..=7, 9..=9, 11..=11],
                ),
                (
                    "pair",
                    &["k", "Up"],
                    &[
                        13..=13,
                        15..=15,
                        17..=17,
                        19..=19,
                        21..=21,
                        23..=23,
                        25..=25,
                        27..=27,
                        29..=29,
                        31..=31,
                    ],
                ),
                ("sixty", &["j"], &[1..=1]),
                ("sixty", &["Up"], &[6..=6]),
            ],
            "the cursor moves between two alerts that look the same",
        ),
        (
            "observability alerts, a title without room for the mark",
            (100, 30),
            &[
                ("alone", &["k", "Up"], &[1..=1]),
                ("pair", &["j", "Down"], &[2..=3, 5..=7, 9..=10]),
                (
                    "pair",
                    &["k", "Up"],
                    &[
                        14..=15,
                        17..=19,
                        21..=22,
                        24..=25,
                        27..=28,
                        30..=31,
                        33..=34,
                        36..=37,
                        39..=39,
                    ],
                ),
                ("sixty", &["j"], &[2..=2, 50..=50]),
                ("sixty", &["k"], &[3..=3]),
                ("sixty", &["Down"], &[4..=4]),
            ],
            "the cursor moves and the title has no room for the mark of the rows",
        ),
        (
            "device timeline, no room for a row",
            (60, 15),
            &[
                ("alone", &["j", "Down", "PageDown"], &[1..=1]),
                ("pair", &["j", "Down", "PageDown"], &[1..=4]),
                ("pair", &["k", "Up", "PageUp"], &[6..=9]),
                ("sixty", &["j"], &[1..=2]),
                ("sixty", &["k"], &[3..=3]),
                ("sixty", &["Down"], &[4..=4]),
                ("sixty", &["PageDown"], &[5..=5]),
                ("sixty", &["Up"], &[6..=6]),
                ("sixty", &["PageUp"], &[7..=7]),
            ],
            "the selected entry moves and no entry has room",
        ),
        (
            "device interfaces, names cut to the same text",
            (60, 15),
            &[
                ("pair", &["j", "Down", "PageDown"], &[2..=2, 4..=4]),
                ("pair", &["k", "Up", "PageUp"], &[6..=6, 8..=8]),
                ("sixty", &["j"], &[2..=2, 9..=9]),
                ("sixty", &["k"], &[3..=3, 10..=10]),
                ("sixty", &["Down"], &[4..=4]),
                ("sixty", &["PageUp"], &[7..=7]),
            ],
            "the selected interface moves and the next one looks the same",
        ),
        (
            "lab, chapters cut to the same text",
            (60, 15),
            &[
                ("alone", &["j", "Down", "PageDown"], &[1..=1]),
                ("pair", &["j", "Down", "PageDown"], &[1..=4]),
                ("pair", &["k", "Up", "PageUp"], &[6..=9]),
                ("sixty", &["j"], &[1..=2, 50..=50]),
                ("sixty", &["k"], &[3..=3]),
                ("sixty", &["Down"], &[4..=4]),
                ("sixty", &["PageDown"], &[5..=5]),
                ("sixty", &["Up"], &[6..=6]),
                ("sixty", &["PageUp"], &[7..=7]),
            ],
            "the selected chapter moves and the next one looks the same",
        ),
        (
            "lab, nodes cut to the same text",
            (60, 15),
            &[
                ("alone", &["j", "Down", "PageDown"], &[1..=1]),
                ("pair", &["j", "Down", "PageDown"], &[1..=4]),
                ("pair", &["k", "Up", "PageUp"], &[6..=9]),
                (
                    "sixty",
                    &["j"],
                    &[1..=2, 9..=9, 12..=12, 18..=18, 25..=25, 27..=27],
                ),
                ("sixty", &["k"], &[3..=3, 10..=10, 13..=13, 20..=20]),
                ("sixty", &["Down"], &[4..=4]),
                ("sixty", &["PageDown"], &[5..=5, 28..=28]),
                ("sixty", &["Up"], &[6..=6]),
                ("sixty", &["PageUp"], &[7..=7]),
            ],
            "the selected node moves and the next one looks the same",
        ),
    ];

    const COMPARED_PARTS: usize = 14;

    fn excepted(state: &Scene) -> bool {
        EXCEPTIONS
            .iter()
            .any(|(name, size, ..)| (state.name.as_str(), state.size) == (*name, *size))
    }

    fn assert_a_notice_shows_exactly_when_a_key_cannot_work(part: usize) {
        let states = noticed_states().filter(|state| !excepted(state)).skip(part);
        let compared = compare(states.step_by(COMPARED_PARTS));
        assert!(compared.idle > 0);
        assert_eq!(compared.differences, []);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_00() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(0);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_01() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(1);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_02() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(2);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_03() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(3);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_04() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(4);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_05() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(5);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_06() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(6);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_07() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(7);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_08() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(8);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_09() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(9);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_10() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(10);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_11() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(11);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_12() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(12);
    }

    #[test]
    fn a_notice_shows_exactly_when_a_key_cannot_work_part_13() {
        assert_a_notice_shows_exactly_when_a_key_cannot_work(13);
    }

    fn look_alike_alerts(name: &str) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        let alerts = (0..40)
            .map(|job| {
                let mut same = alert("srl1", name, "2026-11-09T13:59:00Z");
                same.labels.insert("job".to_string(), format!("{job:02}"));
                same
            })
            .collect();
        model.apply(Update::Alerts(Ok(alerts)));
        model
    }

    fn look_alike_box() -> Model {
        moved(look_alike_alerts("Same"), 'j', 12)
    }

    fn look_alike_timeline() -> Model {
        let mut model = look_alike_alerts("Same");
        open_tab(&mut model, Tab::Timeline);
        focus_tabs(&mut model);
        moved(model, 'j', 28)
    }

    #[test]
    fn a_move_between_two_alerts_that_look_the_same_gives_no_notice() {
        let (width, height) = (100, 30);
        let above = |buffer: &Buffer| {
            let cells = usize::from(width) * usize::from(height - 1);
            buffer.content()[..cells].to_vec()
        };
        type OnTheLast = fn(&Model) -> bool;
        let cases: [(&str, Build, OnTheLast); 2] = [
            ("alerts box", look_alike_box, |model| {
                model.cursor() == Cursor::Alert(model.shown_alerts().len() - 1)
            }),
            ("timeline", look_alike_timeline, |model| {
                model.timeline_row() == model.timeline().len() - 1
            }),
        ];
        for (name, build, on_the_last) in cases {
            let mut model = build();
            let mut same = 0;
            while !on_the_last(&model) {
                let before = settled_buffer(&mut model, width, height);
                press(&mut model, 'j');
                assert_eq!(model.notice(), None, "{name}");
                let after = settled_buffer(&mut model, width, height);
                same += usize::from(above(&after) == above(&before));
            }
            assert!(same > 0, "{name}: every step changes the frame");
        }
    }

    fn long_name(index: usize) -> String {
        format!("{}{index}", "n".repeat(60))
    }

    fn timeline_without_room() -> Model {
        let mut model = timeline_of(5);
        let names: Vec<&str> = SERVICES
            .iter()
            .filter(|row| !matches!(row.service, Service::Alerts | Service::Flows))
            .map(|row| row.compose)
            .collect();
        let rows = names.iter().map(|name| row(name, "running")).collect();
        model.apply(Update::Services(0, defined(&names), Ok(rows)));
        with_an_error_and_the_run_pane(model)
    }

    fn look_alike_interfaces() -> Model {
        let mut model = interfaces_of(5);
        let mut list = model.devices().to_vec();
        for (index, interface) in list[0].interfaces.iter_mut().enumerate() {
            interface.name = long_name(index);
        }
        model.apply(Update::Devices(Ok(list)));
        model
    }

    fn look_alike_chapters() -> Model {
        chapters_named(long_name)
    }

    fn chapters_named(name: fn(usize) -> String) -> Model {
        let dir = fixture("book-lab");
        let located = locate(&dir, Some(&dir)).unwrap();
        let first = stacks(Some(&located), Vec::new()).unwrap().remove(0);
        let chapters = (0..5)
            .map(|index| Stack {
                name: name(index),
                ..first.clone()
            })
            .collect();
        Model::new(Start {
            nodes: located.nodes(),
            topology: Some(located.topology()),
            lab: Some(located),
            home: Workbench::Lab,
            chooser: false,
            ..start(chapters)
        })
    }

    fn look_alike_nodes() -> Model {
        let mut model = nodes_of(5);
        let mut nodes = model.nodes().to_vec();
        for (index, node) in nodes.iter_mut().enumerate() {
            node.name = long_name(index);
        }
        model.apply(Update::Nodes(Ok(nodes)));
        model
    }

    fn without_devices(mut model: Model) -> Model {
        model.apply(Update::Devices(Ok(Vec::new())));
        model
    }

    #[test]
    fn only_the_named_exceptions_leave_the_frame_unchanged_without_a_notice() {
        let mut found = Vec::new();
        for state in noticed_states().filter(excepted) {
            let (name, size) = (state.name.clone(), state.size);
            for difference in compare([state]).differences {
                assert_eq!(difference.notice, None, "{difference:?}");
                let key = match (difference.chosen, difference.pressed.code) {
                    (Some(key), _) | (None, KeyCode::Char(key)) => key.to_string(),
                    (None, code) => format!("{code:?}"),
                };
                found.push((name.clone(), size, difference.part, key, difference.step));
            }
        }
        found.sort();
        let mut named = Vec::new();
        for (name, size, presses, _) in EXCEPTIONS {
            for (part, keys, steps) in *presses {
                for key in *keys {
                    named.extend(
                        steps
                            .iter()
                            .cloned()
                            .flatten()
                            .map(|step| (name.to_string(), *size, *part, key.to_string(), step)),
                    );
                }
            }
        }
        named.sort();
        let missing: Vec<_> = found.iter().filter(|step| !named.contains(step)).collect();
        let unneeded: Vec<_> = named.iter().filter(|step| !found.contains(step)).collect();
        assert!(
            found == named,
            "not named: {missing:?}\nnot needed: {unneeded:?}"
        );
    }

    fn press_all(model: &mut Model, keys: &str) -> Vec<Command> {
        keys.chars()
            .flat_map(|typed| {
                let pressed = match typed {
                    '\n' => KeyCode::Enter,
                    _ => KeyCode::Char(typed),
                };
                code(model, pressed)
            })
            .collect()
    }

    #[test]
    fn the_menu_over_the_chooser_holds_no_row_of_the_simulator() {
        for scenarios in [false, true] {
            let chooser_over_sonda = || {
                let mut model = sonda_tab();
                if scenarios {
                    sonda_rows(&mut model);
                }
                press(&mut model, 'e');
                assert!(model.chooser());
                model
            };
            for keys in ["n", "d", "a\n", "aj\n"] {
                let mut model = chooser_over_sonda();
                assert_eq!(press_all(&mut model, keys), [], "{keys:?}");
                assert_eq!(model.sonda().prompt(), &data::Prompt::None, "{keys:?}");
            }
            let mut model = chooser_over_sonda();
            press(&mut model, 'a');
            let screen = drawn(&mut model, 100, 30).join("\n");
            assert!(screen.contains("no actions here"), "{screen}");
            assert!(!screen.contains("load scenario"), "{screen}");
        }
    }

    fn one_spaced(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    const QUESTION: Option<&str> = Some(" question ");

    fn open_to_answer(model: &Model) -> Vec<(Option<&'static str>, String)> {
        let login = model.login_entry().map(|entry| match entry {
            LoginEntry::User { .. } => "user for the devices:".to_string(),
            LoginEntry::Password { user, .. } => format!("password for {user}:"),
        });
        let prompt = match model.sonda().prompt() {
            data::Prompt::None => None,
            data::Prompt::Path(path) => Some((None, format!("load: {path}"))),
            data::Prompt::Load(path) => Some((QUESTION, format!("load {path} into the simulator"))),
            data::Prompt::Delete(_) => Some((QUESTION, "? y/n".to_string())),
        };
        let entry = model.entry().map(|(device, _)| format!("run on {device}:"));
        let filter = model.typed_filter().map(|text| format!("filter: {text}"));
        [
            model.question().map(|question| (QUESTION, question.text())),
            model
                .flap_form()
                .map(|form| (Some(" flap "), format!("on {}: down for", form.device()))),
            entry.map(|text| (None, text)),
            filter.map(|text| (None, text)),
            login.map(|text| (None, text)),
            prompt,
        ]
        .into_iter()
        .flatten()
        .map(|(title, text)| (title, one_spaced(&text)))
        .collect()
    }

    #[test]
    fn nothing_to_answer_is_open_under_a_layer() {
        type IsOpen = fn(&Model) -> bool;
        let layers: [(&str, IsOpen); 5] = [
            ("?", Model::help),
            ("a", |model| model.menu().is_some()),
            ("e", Model::chooser),
            ("e?", |model| model.chooser() && model.help()),
            ("ea", |model| model.chooser() && model.menu().is_some()),
        ];
        let mut reached = [0; 5];
        let mut answered = 0;
        let mut hidden = Vec::new();
        for state in compared_states() {
            for (at, (opening, is_open)) in layers.iter().enumerate() {
                let under = |down: usize| {
                    let mut model = state.settled();
                    press_all(&mut model, opening);
                    press_all(&mut model, &"j".repeat(down));
                    model
                };
                let mut model = under(0);
                if !is_open(&model) {
                    continue;
                }
                reached[at] += 1;
                let rows = model.menu().map_or(0, |_| model.menu_rows().len());
                let presses = every_key()
                    .into_iter()
                    .map(|pressed| (0, pressed))
                    .chain((1..rows).map(|row| (row, KeyCode::Enter)));
                for (down, pressed) in presses {
                    if down > 0 {
                        model = under(down);
                    }
                    let answer = answer_to(&mut model, KeyEvent::from(pressed));
                    for (title, text) in open_to_answer(&model) {
                        answered += 1;
                        let (width, height) = state.size;
                        let buffer = settled_buffer(&mut model, width, height);
                        let rows = match title {
                            Some(title) => boxed(&buffer, title, true),
                            None => rows_of(&buffer),
                        };
                        if !one_spaced(&rows.join(" ")).contains(&text) {
                            hidden.push(format!("{} {opening} {pressed:?}: {text}", state.name));
                        }
                    }
                    if !matches!(answer, Answer::Idle) {
                        model = under(0);
                    }
                }
            }
        }
        assert!(reached.iter().all(|count| *count > 0), "{reached:?}");
        assert!(answered > 0);
        assert!(hidden.is_empty(), "{hidden:#?}");
    }

    #[test]
    fn the_help_and_the_menu_answer_a_key_of_the_layer_below() {
        let with_a_scenario: Build = || {
            let mut model = sonda_tab();
            sonda_rows(&mut model);
            model
        };
        let filter = "/ filters the devices, the alerts or a log";
        let tab = "Tab and Shift-Tab change the tab where there are tabs";
        let window = "- + change the time window of the timeline and the graphs";
        let cases: [(&str, Build, &str, KeyCode, &str); 16] = [
            (
                "help",
                lab_devices_model,
                "?",
                KeyCode::Char('1'),
                "the workbenches are 1 to 4",
            ),
            (
                "help",
                lab_devices_model,
                "?",
                KeyCode::Char('e'),
                "e does nothing here",
            ),
            ("help", lab_devices_model, "?", KeyCode::Char('/'), filter),
            ("help", lab_devices_model, "?", KeyCode::Char('-'), window),
            ("help", lab_devices_model, "?", KeyCode::Tab, tab),
            (
                "help",
                lab_devices_model,
                "?",
                KeyCode::Char('m'),
                "m works on a device",
            ),
            (
                "full help",
                lab_devices_model,
                "??",
                KeyCode::Char('e'),
                "e does nothing here",
            ),
            (
                "help over sonda",
                with_a_scenario,
                "?",
                KeyCode::Char('d'),
                "d works on an environment",
            ),
            (
                "menu",
                lab_devices_model,
                "a",
                KeyCode::Char('?'),
                "? does nothing here",
            ),
            (
                "menu",
                lab_devices_model,
                "a",
                KeyCode::Char('1'),
                "the workbenches are 1 to 4",
            ),
            (
                "menu",
                lab_devices_model,
                "a",
                KeyCode::Char('e'),
                "e does nothing here",
            ),
            ("menu", lab_devices_model, "a", KeyCode::Char('/'), filter),
            ("menu", lab_devices_model, "a", KeyCode::Tab, tab),
            (
                "menu",
                lab_devices_model,
                "a",
                KeyCode::Char('m'),
                "m works on a device",
            ),
            (
                "menu over sonda",
                with_a_scenario,
                "a",
                KeyCode::Char('d'),
                "d works on an environment",
            ),
            (
                "menu over the chooser",
                with_a_scenario,
                "ea",
                KeyCode::Char('d'),
                "d works on an environment",
            ),
        ];
        for (layer, build, opening, pressed, text) in cases {
            let mut model = build();
            settled(&mut model, 60, 15);
            press_all(&mut model, opening);
            let open = (
                model.help(),
                model.help_all(),
                model.menu(),
                model.chooser(),
            );

            assert_eq!(code(&mut model, pressed), [], "{layer}: {pressed:?}");

            let rows = settled(&mut model, 60, 15);
            assert_eq!(rows[14].trim(), text, "{layer}: {pressed:?}");
            let now = (
                model.help(),
                model.help_all(),
                model.menu(),
                model.chooser(),
            );
            assert_eq!(now, open, "{layer}: {pressed:?}");
        }
    }

    #[test]
    fn a_screen_too_small_answers_no_question() {
        let push: Build = || moved(config_differs("set / a b on\n"), 'P', 1);
        let quit: Build = || moved(session(false), 'q', 1);
        for (name, build, keys) in [("push", push, "yn\n"), ("quit", quit, "ynq\n")] {
            let mut model = build();
            let asked = one_spaced(&model.question().unwrap().text());
            let small = settled(&mut model, 59, 15).join("\n");
            assert!(small.contains(TOO_SMALL), "{name}: {small}");

            assert_eq!(press_all(&mut model, keys), [], "{name}");
            assert_eq!(code(&mut model, KeyCode::Esc), [], "{name}");

            assert!(!model.quit(), "{name}");
            let buffer = settled_buffer(&mut model, 100, 30);
            let rows = boxed(&buffer, " question ", true).join(" ");
            assert!(one_spaced(&rows).contains(&asked), "{name}: {rows}");
            assert_ne!(press_all(&mut model, "y"), [], "{name}");
        }

        let mut model = push();
        assert!(model.question().is_some());
        settled(&mut model, 59, 15);
        assert_eq!(press_all(&mut model, "q"), [Command::Quit]);

        let running: Build = || running_with(&[]);
        let live: Build = || session(false);
        for (name, build) in [("a running action", running), ("a live session", live)] {
            let mut model = build();
            settled(&mut model, 60, 14);

            assert_eq!(press_all(&mut model, "q"), [], "{name}");

            assert_eq!(model.question(), None, "{name}");
            assert!(!model.quit(), "{name}");
        }
        let mut model = running();
        settled(&mut model, 60, 14);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(handle(&mut model, ctrl_c), [Command::Stop]);
    }

    const LOAD_KEYS: &str = "nq.yml\n";

    fn asked() -> [(&'static str, Build, &'static str); 10] {
        [
            ("destroy", services_bench, "X"),
            ("maintenance", devices_bench, "m"),
            ("push", || config_differs("set / a b on\n"), "P"),
            ("flap", flappable, "F\n"),
            ("run", lab_devices_that_ask, "sshow version\n"),
            ("quit in a run", || running_with(&[]), "q"),
            ("quit with a session", || session(false), "q"),
            (
                "quit in a run with a session",
                || moved(session(false), 'g', 1),
                "q",
            ),
            ("simulator load", sonda_that_asks, LOAD_KEYS),
            ("simulator delete", sonda_that_asks, "d"),
        ]
    }

    #[test]
    fn every_question_shows_whole_in_one_box_and_the_help_or_the_menu_under_it_comes_back() {
        for (name, build, keys) in asked() {
            for opening in ["", "?", "??", "a"] {
                if !opening.is_empty() && keys != "q" {
                    continue;
                }
                for (width, height) in [(60, 15), (80, 24), (100, 30), (150, 40)] {
                    let mut model = build();
                    settled(&mut model, width, height);
                    press_all(&mut model, opening);
                    let layers = |model: &Model| (model.help(), model.help_all(), model.menu());
                    let open = layers(&model);
                    press_all(&mut model, keys);
                    let (text, command) = model.open_question().unwrap();
                    let whole = one_spaced(&format!("{text} {}", command.unwrap_or_default()));

                    let buffer = settled_buffer(&mut model, width, height);

                    let label = format!("{name} {opening} {width}x{height}");
                    let screen = rows_of(&buffer).join("\n");
                    let inside = boxed(&buffer, " question ", true);
                    assert_eq!(one_spaced(&inside.join(" ")), whole, "{label}\n{screen}");
                    code(&mut model, KeyCode::Esc);
                    assert_eq!(model.open_question(), None, "{label}");
                    assert_eq!(layers(&model), open, "{label}");
                }
            }
        }
    }

    #[test]
    fn a_question_or_the_flap_form_leaves_every_pane_its_size() {
        let form: (&str, Build, &str) = ("flap form", flappable, "F");
        for (name, build, keys) in asked().into_iter().chain([form]) {
            for (width, height) in [(60, 15), (80, 24), (100, 30), (150, 40)] {
                let area = Rect::new(0, 0, width, height);
                let sizes = |model: &mut Model| {
                    settled(model, width, height);
                    let (_, panes) = regions(model, area);
                    let run = run_view(model, area).map(|run| (run.overflow, run.cut_rows));
                    (panes, terminal_size(model, area), run)
                };
                let mut model = build();
                let before = sizes(&mut model);
                press_all(&mut model, keys);
                let open = model.open_question().is_some() || model.flap_form().is_some();
                assert!(open, "{name}");

                assert_eq!(sizes(&mut model), before, "{name} {width}x{height}");
            }
        }
    }

    #[test]
    fn a_simulator_question_stands_in_the_box_over_an_unchanged_view() {
        let details: Build = || tabbed(sonda_that_asks(), 1);
        let load = "load q.yml into the simulator at http://localhost:8080? y/n";
        for (keys, text) in [(LOAD_KEYS, load), ("d", "delete cpu? y/n")] {
            for (part, build) in [("list", sonda_that_asks as Build), ("details", details)] {
                for (width, height) in [(60, 15), (80, 24), (100, 30), (150, 40)] {
                    let mut model = build();
                    let before = settled(&mut model, width, height);
                    press_all(&mut model, keys);

                    let buffer = settled_buffer(&mut model, width, height);

                    let rows = rows_of(&buffer);
                    let label = format!("{keys:?} {part} {width}x{height}\n{}", rows.join("\n"));
                    let inside = boxed(&buffer, " question ", true).join(" ");
                    assert_eq!(one_spaced(&inside), text, "{label}");
                    assert_eq!(rows.last().unwrap(), " y yes  Esc no", "{label}");
                    assert_eq!(doubles(&buffer), ["question"], "{label}");
                    let bottom = before.iter().rposition(|row| row.contains("q quit"));
                    let bottom = bottom.unwrap();
                    assert!(before[bottom].contains("r refresh"), "{label}");
                    assert_eq!(rows[bottom], before[bottom], "{label}");
                    code(&mut model, KeyCode::Esc);
                    assert_eq!(settled(&mut model, width, height), before, "{label}");
                }
            }
        }
    }

    #[test]
    fn the_flap_form_stands_whole_in_a_box_with_its_keys_on_the_key_line() {
        let picking: Build = || devices_model(environment_located("infrahub"));
        let own = "Flap ethernet-1/1 on nobs-t-srl1: down for [5] seconds, [1] times";
        let picked = "Flap [ethernet-1/1] on srl1: down for [60] seconds, [2] times";
        let own_keys = " Tab next  Enter run  Esc cancel";
        let picked_keys = " Tab next  ←/→ interface  Enter run  Esc cancel";
        let cases = [
            (flappable as Build, own, own_keys, ["[5]", "[1]"]),
            (picking, picked, picked_keys, ["[ethernet-1/1]", "[60]"]),
        ];
        for (build, text, keys, [first, second]) in cases {
            for (width, height) in [(60, 15), (80, 24), (100, 30), (150, 40)] {
                let mut model = build();
                settled(&mut model, width, height);
                press_all(&mut model, "F");

                let buffer = settled_buffer(&mut model, width, height);

                let rows = rows_of(&buffer);
                let label = format!("{width}x{height}\n{}", rows.join("\n"));
                let inside = boxed(&buffer, " flap ", true);
                assert_eq!(one_spaced(&inside.join(" ")), text, "{label}");
                assert_eq!(inside.len(), if width == 60 { 2 } else { 1 }, "{label}");
                assert_eq!(rows.last().unwrap(), keys, "{label}");
                assert_eq!(doubles(&buffer), ["flap"], "{label}");
                let styles = |buffer: &Buffer| [first, second].map(|at| cell_style(buffer, at));
                let [chosen, other] = styles(&buffer);
                let bar = theme().selected_row().add_modifier;
                assert!(chosen.add_modifier.contains(bar), "{label}");
                assert_ne!(chosen, other, "{label}");
                assert_ne!(other, cell_style(&buffer, "Flap "), "{label}");
                code(&mut model, KeyCode::Tab);
                let after = styles(&settled_buffer(&mut model, width, height));
                assert_eq!(after, [other, chosen], "{label}");
            }
        }
    }

    #[test]
    fn a_refused_value_of_the_flap_form_shows_its_reason_until_the_next_key() {
        let picking: Build = || devices_model(environment_located("infrahub"));
        let long: Build = || {
            let mut model = lab_devices_model();
            let mut devices = model.devices().to_vec();
            devices[0].name = "nobs-t-srl1-in-a-long-row".to_string();
            model.apply(Update::Nodes(Ok(vec![NodeRow {
                name: devices[0].name.clone(),
                kind: "nokia_srlinux".to_string(),
                state: Some("running".to_string()),
            }])));
            model.apply(Update::Devices(Ok(devices)));
            model
        };
        let own_keys = " Tab next  Enter run  Esc cancel";
        let picked_keys = " Tab next  ←/→ interface  Enter run  Esc cancel";
        let cases = [
            (flappable as Build, "nobs-t-srl1", own_keys),
            (long, "nobs-t-srl1-in-a-long-row", own_keys),
            (picking, "srl1", picked_keys),
        ];
        let next_keys = [
            KeyCode::Char('7'),
            KeyCode::Backspace,
            KeyCode::Tab,
            KeyCode::Left,
            KeyCode::Right,
        ];
        for (build, device, keys) in cases {
            let reason = format!("nobs: flap {device}: the delay must be 1 to 300 seconds");
            for (width, height) in [(60, 15), (80, 24), (100, 30), (150, 40)] {
                for next in next_keys {
                    let mut model = build();
                    settled(&mut model, width, height);
                    press_all(&mut model, "z");
                    assert!(model.notice().is_some(), "{device}");
                    press_all(&mut model, "F");
                    let label = format!("{device} {width}x{height} {next:?}");
                    let opened = settled(&mut model, width, height);
                    assert_eq!(opened.last().unwrap(), keys, "{label}");
                    if model.flap_form().unwrap().picks() {
                        code(&mut model, KeyCode::Tab);
                    }
                    code(&mut model, KeyCode::Backspace);
                    code(&mut model, KeyCode::Backspace);

                    assert_eq!(press_all(&mut model, "0\n"), [], "{label}");

                    let buffer = settled_buffer(&mut model, width, height);
                    let rows = rows_of(&buffer);
                    let taken = if reason.len() < usize::from(width) {
                        1
                    } else {
                        2
                    };
                    let last = rows[rows.len() - taken..].join(" ");
                    assert_eq!(one_spaced(&last), reason, "{label}\n{}", rows.join("\n"));
                    let inside = one_spaced(&boxed(&buffer, " flap ", true).join(" "));
                    assert!(inside.starts_with("Flap "), "{label}: {inside}");
                    let end = format!("on {device}: down for [0] seconds, [");
                    assert!(inside.contains(&end), "{label}: {inside}");
                    assert!(inside.ends_with("] times"), "{label}: {inside}");

                    code(&mut model, next);

                    let after = settled(&mut model, width, height);
                    assert_eq!(after.last().unwrap(), keys, "{label}");
                    assert!(model.flap_form().is_some(), "{label}");
                }
            }
        }
    }

    #[test]
    fn a_question_that_needs_more_rows_than_the_box_has_ends_with_a_mark() {
        let parts: Vec<String> = (1..=90).map(|part| format!("part-{part:02}")).collect();
        for (name, full) in [(parts.join(" "), false), ("x".repeat(800), true)] {
            let mut model = opened_among(vec![Stack {
                name,
                ..stack("a", &[])
            }]);
            press_all(&mut model, "X");
            let text = one_spaced(&model.question().unwrap().text());

            let buffer = settled_buffer(&mut model, 60, 15);

            let rows = rows_of(&buffer);
            let screen = rows.join("\n");
            let inside = boxed(&buffer, " question ", true);
            let last = inside.last().unwrap().trim_start();
            assert!(last.trim_end().ends_with('…'), "{screen}");
            assert_eq!(text_width(last) == 53, full, "{screen}");
            let shown = one_spaced(&inside.join(" "));
            let kept = shown.strip_suffix('…').unwrap().replace(' ', "");
            assert!(text.replace(' ', "").starts_with(&kept), "{screen}");
            assert_eq!(rows.last().unwrap(), " y yes  Esc no", "{screen}");
        }
    }

    #[test]
    fn a_link_under_a_box_is_not_written_and_a_link_beside_it_is() {
        let link_rows = |keys: &str| {
            let mut model = opened("nobs-t-packt");
            let mut web = row("web", "running");
            web.publishers = (9010..9030)
                .map(|port| nobs_core::lab::Publisher {
                    url: None,
                    published_port: Some(port),
                    target_port: None,
                    protocol: None,
                })
                .collect();
            model.apply(listing(0, Ok(vec![web])));
            model.set_links(true);
            press_all(&mut model, keys);
            settled(&mut model, 210, 40);
            let mut terminal = Terminal::new(TestBackend::new(210, 40)).unwrap();
            let buffer = terminal.draw(|frame| draw(frame, &model)).unwrap().buffer;
            let mut whole = 0;
            let mut cut = 0;
            for y in 0..40 {
                let cells = || (0..210).map(|x| &buffer[(x, y)]);
                let row: String = cells().map(|cell| cell.symbol()).collect();
                let skipped = cells()
                    .filter(|cell| cell.diff_option == CellDiffOption::Skip)
                    .count();
                match row.split_once("\x1b\\") {
                    Some((_, shown)) => {
                        let (text, rest) = shown.split_once("\x1b]8;;\x1b\\").unwrap();
                        assert!(rest.starts_with(&text[1..]), "{keys}: {row}");
                        assert_eq!(skipped, text.len() - 1, "{keys}: {row}");
                        whole += 1;
                    }
                    None => {
                        assert_eq!(skipped, 0, "{keys}: {row}");
                        cut += usize::from(row.contains("http") || row.contains("host:90"));
                    }
                }
            }
            (whole, cut)
        };

        assert_eq!(link_rows(""), (20, 0));
        for keys in ["d", "a"] {
            let (whole, cut) = link_rows(keys);
            assert!(whole > 0 && cut > 0, "{keys}: {whole} {cut}");
        }
        assert_eq!(link_rows("?"), (0, 0));
    }

    #[test]
    fn a_question_too_long_for_the_box_keeps_its_text_whole_and_drops_its_command() {
        let parts: Vec<String> = (1..=48).map(|part| format!("part-{part:02}")).collect();
        let mut model = opened_among(vec![Stack {
            name: parts.join(" "),
            ..stack("a", &[])
        }]);
        press_all(&mut model, "X");
        let question = model.question().unwrap();
        let text = one_spaced(&question.text());
        let command = one_spaced(question.command().unwrap());

        for (width, height, shown) in [
            (60, 15, text.clone()),
            (100, 30, format!("{text} {command}")),
        ] {
            let buffer = settled_buffer(&mut model, width, height);
            let inside = boxed(&buffer, " question ", true);
            let screen = rows_of(&buffer).join("\n");
            assert_eq!(one_spaced(&inside.join(" ")), shown, "{screen}");
        }
    }

    #[test]
    fn with_a_question_open_the_key_line_says_yes_and_no_and_only_its_box_has_the_focus() {
        for (name, build, keys) in asked() {
            for opening in ["", "?", "a"] {
                if !opening.is_empty() && keys != "q" {
                    continue;
                }
                for (width, height) in [(60, 15), (100, 30)] {
                    let mut model = build();
                    settled(&mut model, width, height);
                    press_all(&mut model, opening);
                    press_all(&mut model, keys);

                    let buffer = settled_buffer(&mut model, width, height);

                    let rows = rows_of(&buffer);
                    let screen = rows.join("\n");
                    assert_eq!(rows.last().unwrap(), " y yes  Esc no", "{name}\n{screen}");
                    assert_eq!(doubles(&buffer), ["question"], "{name}\n{screen}");
                }
            }
        }
    }

    fn settled_rows(model: &mut Model, (width, height): (u16, u16)) -> Vec<String> {
        looped(model, Rect::new(0, 0, width, height));
        settled(model, width, height)
    }

    #[test]
    fn a_link_drops_control_characters_from_its_url() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 4, 1));
        link(&mut buffer, 0, 0, "ab", "u\x1b]8;;\x07\nv");
        assert_eq!(
            buffer[(0, 0)].symbol(),
            "\x1b]8;;u]8;;v\x1b\\ab\x1b]8;;\x1b\\"
        );
    }

    #[test]
    fn a_link_covers_the_cells_its_text_is_wide() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 5, 1));
        link(&mut buffer, 0, 0, "日本", "u");
        assert_eq!(
            buffer[(0, 0)].diff_option,
            CellDiffOption::ForcedWidth(NonZeroU16::new(4).unwrap())
        );
        for covered in 1..4 {
            assert_eq!(buffer[(covered, 0)].diff_option, CellDiffOption::Skip);
        }
        assert_ne!(buffer[(4, 0)].diff_option, CellDiffOption::Skip);
    }

    #[test]
    fn fit_and_wrapped_measure_a_wide_character_as_two_cells() {
        assert_eq!(fit("日本", 5), "日本 ");
        assert_eq!(fit("日本語", 5), "日本…");
        assert_eq!(fit("日本語", 4), "日… ");
        assert_eq!(widest(["名前"], &[["a"]]), [4]);
        assert_eq!(wrapped("日本語 ab", 4), ["日本", "語", "ab"]);
        assert_eq!(wrapped("日本語 a", 4), ["日本", "語 a"]);
    }

    #[test]
    fn a_chip_is_as_wide_as_the_cells_of_its_word_and_its_two_spaces() {
        assert_eq!(chip_width("日本"), chip("日本", Style::new()).width());
    }

    #[test]
    fn a_fitted_line_counts_an_emoji_as_two_cells() {
        let line = fitted(vec![("🔥 abc".to_string(), Style::new())], 4);
        assert_eq!(line.to_string(), "🔥 …");
        assert_eq!(line.width(), 4);
        let whole = fitted(vec![("🔥 ab".to_string(), Style::new())], 5);
        assert_eq!(whole.to_string(), "🔥 ab");
    }

    fn filled(names: &[&str], series: Series) -> Update {
        let points: Vec<(i64, f64)> = (-1800..=0)
            .step_by(10)
            .map(|at| (at, 2.0 + (at % 90) as f64))
            .collect();
        Update::History(Ok(names
            .iter()
            .map(|name| (Key::Device(name.to_string(), series), points.clone()))
            .collect()))
    }

    #[test]
    fn a_wide_device_overview_gives_each_graph_at_least_24_bar_cells_and_keeps_the_alert_whole() {
        let mut model = devices_bench();
        model.apply(Update::Alerts(Ok(vec![alert(
            "srl1",
            "BgpSessionNotUp",
            "2026-11-09T13:53:32Z",
        )])));
        model.apply(filled(&["srl1"], Series::InterfacesUp));
        open_tab(&mut model, Tab::Overview);

        let rows = drawn(&mut model, 150, 40);

        let screen = rows.join("\n");
        let graph = rows
            .iter()
            .find(|row| row.contains("interfaces up "))
            .unwrap_or_else(|| panic!("{screen}"));
        let bars = graph.chars().filter(|sign| "▁▂▃▄▅▆▇█".contains(*sign));
        assert!(bars.count() >= 24, "{screen}");
        assert!(
            rows.iter()
                .any(|row| row.contains("▲ BgpSessionNotUp") && row.contains("firing for")),
            "{screen}"
        );
    }

    #[test]
    fn a_wide_device_overview_stays_one_column_when_its_facts_leave_a_graph_under_20_cells() {
        let mut model = devices_bench();
        let mut device = model.devices()[0].clone();
        device.site = Some("a-site-with-a-long-name".to_string());
        model.apply(Update::Devices(Ok(vec![device])));
        model.apply(filled(&["srl1"], Series::InterfacesUp));
        open_tab(&mut model, Tab::Overview);

        let rows = drawn(&mut model, 150, 40);

        let screen = rows.join("\n");
        let graph = rows
            .iter()
            .find(|row| row.contains("interfaces up "))
            .unwrap_or_else(|| panic!("{screen}"));
        let bars = graph.chars().filter(|sign| "▁▂▃▄▅▆▇█".contains(*sign));
        assert!(bars.count() >= 20, "{screen}");
        assert!(rows.iter().any(|row| row.contains("││ Graphs")), "{screen}");
    }

    #[test]
    fn the_alerts_box_under_the_devices_keeps_the_alert_name_whole_and_a_peer_only_when_whole() {
        let names = names::Names::default();
        let mut peered = alert("srl1", "BgpSessionNotUp", "2026-11-09T13:53:32Z");
        peered
            .labels
            .insert(names.bgp.peer.clone(), "10.1.99.2".to_string());
        for (width, height) in [(100, 30), (150, 40)] {
            let mut model = devices_bench();
            model.apply(Update::Alerts(Ok(vec![peered.clone()])));

            let rows = drawn(&mut model, width, height);

            let screen = rows.join("\n");
            let row = rows
                .iter()
                .skip_while(|row| !row.starts_with("├ alerts"))
                .nth(1)
                .unwrap_or_else(|| panic!("{screen}"));
            let pane: String = row.chars().take_while(|sign| *sign != '›').collect();
            assert!(
                pane.contains("▲ BgpSessionNotUp "),
                "{width}x{height}\n{screen}"
            );
            assert!(!pane.contains('…'), "{width}x{height}\n{screen}");
            assert!(
                pane.contains("BgpSessionNotUp 10.1.99.2 ") || !pane.contains("10.1."),
                "{width}x{height}\n{screen}"
            );
        }
    }

    #[test]
    fn the_metrics_chart_sits_on_the_bottom_of_its_box_and_the_table_takes_the_rows_above() {
        let mut model = devices_bench();
        let first = model.devices()[0].clone();
        let names: Vec<String> = (1..=12).map(|index| format!("d{index:02}")).collect();
        let list = names
            .iter()
            .map(|name| {
                let mut device = first.clone();
                device.name = name.clone();
                device
            })
            .collect();
        model.apply(Update::Devices(Ok(list)));
        let named: Vec<&str> = names.iter().map(String::as_str).collect();
        model.apply(filled(&named, Series::TrafficIn));
        let mut model = moved(model, '3', 1);
        while model.tab() != Tab::Metrics {
            press(&mut model, ']');
        }

        let rows = drawn(&mut model, 150, 40);

        let screen = rows.join("\n");
        let bottom = rows
            .iter()
            .position(|row| row.starts_with("╰ metrics"))
            .unwrap_or_else(|| panic!("{screen}"));
        let inside = |row: &str| {
            row.trim_matches(|sign| sign == '│' || sign == ' ')
                .to_string()
        };
        assert!(!inside(&rows[bottom - 1]).is_empty(), "{screen}");
        assert!(
            names
                .iter()
                .all(|name| rows.iter().any(|row| row.contains(&format!("● {name} ")))),
            "{screen}"
        );
        let table = metrics_parts(&model, Rect::new(0, 0, 148, 30))[0];
        assert_eq!(table.bottom(), 30 - GRAPH_MOST);
    }

    #[test]
    fn a_service_s_last_lines_wrap_whole_and_its_overview_has_two_columns_from_80() {
        let mut model = services_bench();
        let long = "level=info ts=13:42:00 msg=\"Server is ready to receive web requests\" component=web listen=0.0.0.0:9090 end-of-line";
        model.apply(Update::Logs(
            0,
            "sonda-server".to_string(),
            Ok(vec![format!("2026-11-09T13:53:32Z {long}")]),
        ));
        open_tab(&mut model, Tab::Overview);

        for (width, height) in [(150, 40), (120, 30)] {
            let rows = drawn(&mut model, width, height);
            let screen = rows.join("\n");
            let heading = rows
                .iter()
                .find(|row| row.contains("Last lines"))
                .unwrap_or_else(|| panic!("{screen}"));
            assert!(!heading.contains("image"), "{width}x{height}\n{screen}");
            assert!(screen.contains("end-of-line"), "{width}x{height}\n{screen}");
            assert!(!screen.contains("msg=\"Server is ready to …"), "{screen}");
        }
        let first_row = |width: usize| service_lines(&model, width, 40).0[0].to_string();
        assert!(first_row(80).contains("Last lines"));
        assert!(!first_row(79).contains("Last lines"));
    }
}
