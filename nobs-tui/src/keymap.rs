use crossterm::event::KeyCode;

use nobs_core::status::Service;

use crate::actions::{self, arguments, Action, ACTIONS, NODE_DEVICE};
use crate::shell::{
    workbench_place, works_on, Command, Cursor, Focus, Model, Need, Tab, Workbench, SONDA_ACTIONS,
};
use crate::terminal::{State, SHELL};

#[must_use]
pub(crate) enum Answer {
    Did(Vec<Command>),
    Said(String),
    Idle,
}

impl Answer {
    pub(crate) fn changed(changed: bool) -> Answer {
        if changed {
            Answer::Did(Vec::new())
        } else {
            Answer::Idle
        }
    }

    pub(crate) fn sent(commands: Vec<Command>) -> Answer {
        if commands.is_empty() {
            Answer::Idle
        } else {
            Answer::Did(commands)
        }
    }

    pub(crate) fn and(self, next: Answer) -> Answer {
        match (self, next) {
            (Answer::Did(mut commands), Answer::Did(more)) => {
                commands.extend(more);
                Answer::Did(commands)
            }
            (Answer::Did(commands), _) | (_, Answer::Did(commands)) => Answer::Did(commands),
            (_, next) => next,
        }
    }

    pub(crate) fn commands(self) -> Vec<Command> {
        match self {
            Answer::Did(commands) => commands,
            Answer::Said(_) | Answer::Idle => Vec::new(),
        }
    }
}

struct Key {
    codes: &'static [KeyCode],
    shown: &'static str,
    short: Option<&'static str>,
    full: &'static str,
    word: &'static str,
    group: Group,
    idle: Idle,
}

pub(crate) struct Watched {
    pub(crate) codes: &'static [KeyCode],
    idle: Idle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Move,
    Open,
    Act,
}

#[derive(Clone, Copy)]
enum Idle {
    Text(&'static str),
    InSonda(&'static str),
    Tab,
    Workbench,
    DoesNothing,
}

const MOVE: Key = Key {
    codes: &[
        KeyCode::Char('j'),
        KeyCode::Char('k'),
        KeyCode::Up,
        KeyCode::Down,
    ],
    shown: "j/k",
    short: Some("j/k"),
    full: "j k ↑ ↓",
    word: "move",
    group: Group::Move,
    idle: Idle::Text("already at the end of this list or text"),
};

const PAGE: Key = Key {
    codes: &[KeyCode::PageUp, KeyCode::PageDown],
    shown: "PgUp PgDn",
    short: Some("PgUp PgDn"),
    full: "PgUp PgDn",
    word: "move a page",
    group: Group::Move,
    idle: MOVE.idle,
};

const ENTER: Key = Key {
    codes: &[KeyCode::Right, KeyCode::Char('l'), KeyCode::Enter],
    shown: "Enter",
    short: Some("→ l Enter"),
    full: "Enter",
    word: "open",
    group: Group::Open,
    idle: Idle::Text("nothing to open here"),
};

const ESC: Key = Key {
    codes: &[KeyCode::Left, KeyCode::Char('h'), KeyCode::Esc],
    shown: "Esc",
    short: Some("← h Esc"),
    full: "Esc",
    word: "back",
    group: Group::Move,
    idle: Idle::Text("already at the top"),
};

const TAB: Key = Key {
    codes: &[KeyCode::Tab, KeyCode::BackTab],
    shown: "Tab",
    short: Some("Tab"),
    full: "Tab",
    word: "next tab",
    group: Group::Move,
    idle: Idle::Tab,
};

const BRACKETS: Key = Key {
    codes: &[KeyCode::Char('['), KeyCode::Char(']')],
    shown: "[ ]",
    short: None,
    full: "[ ]",
    word: "tab",
    group: Group::Move,
    idle: Idle::Text("[ ] change the tab where there are tabs"),
};

const FILTER: Key = Key {
    codes: &[KeyCode::Char('/')],
    shown: "/",
    short: Some("/"),
    full: "/",
    word: "filter",
    group: Group::Act,
    idle: Idle::Text("/ filters the devices, the alerts or a log"),
};

const PAUSE: Key = Key {
    codes: &[KeyCode::Char('f')],
    shown: "f",
    short: Some("f"),
    full: "f",
    word: "follow",
    group: Group::Act,
    idle: Idle::Text("f pauses or follows a log or the run pane"),
};

const DIFFERENCE: Key = Key {
    codes: &[KeyCode::Char('n'), KeyCode::Char('N')],
    shown: "n N",
    short: Some("n N"),
    full: "n N",
    word: "next/previous difference",
    group: Group::Act,
    idle: Idle::Text("n N find differences in the Config tab; n loads in Sonda"),
};

const VIEW: Key = Key {
    codes: &[KeyCode::Char('v')],
    shown: "v",
    short: Some("v"),
    full: "v",
    word: "intended",
    group: Group::Act,
    idle: Idle::Text("v switches the view of the Config tab"),
};

const WINDOW: Key = Key {
    codes: &[KeyCode::Char('-'), KeyCode::Char('+')],
    shown: "- +",
    short: Some("- +"),
    full: "- +",
    word: "window",
    group: Group::Act,
    idle: Idle::Text("- + change the time window of the timeline and the graphs"),
};

const ERROR: Key = Key {
    codes: &[KeyCode::Char('x')],
    shown: "x",
    short: Some("x"),
    full: "x",
    word: "close the error",
    group: Group::Act,
    idle: Idle::Text("x closes the red error line when one shows"),
};

const CLOSE: Key = Key {
    codes: &[KeyCode::Char('c')],
    shown: "c",
    short: Some("c"),
    full: "c",
    word: "close session",
    group: Group::Act,
    idle: Idle::Text("c closes a terminal session in the terminal tab"),
};

const YES: Key = Key {
    codes: &[KeyCode::Char('y')],
    shown: "y",
    short: Some("y"),
    full: "y",
    word: "yes",
    group: Group::Act,
    idle: Idle::Text("y answers a question"),
};

const LOAD: Key = Key {
    codes: &[KeyCode::Char(SONDA_ACTIONS[0].key)],
    shown: "n",
    short: Some("n"),
    full: "n",
    word: "load",
    group: Group::Act,
    idle: DIFFERENCE.idle,
};

const DELETE: Key = Key {
    codes: &[KeyCode::Char(SONDA_ACTIONS[1].key)],
    shown: "d",
    short: Some("d"),
    full: "d",
    word: "delete",
    group: Group::Act,
    idle: Idle::InSonda("d deletes the selected scenario; none is selected"),
};

const DIGITS: Key = Key {
    codes: &[
        KeyCode::Char('1'),
        KeyCode::Char('2'),
        KeyCode::Char('3'),
        KeyCode::Char('4'),
        KeyCode::Char('5'),
        KeyCode::Char('6'),
        KeyCode::Char('7'),
        KeyCode::Char('8'),
        KeyCode::Char('9'),
    ],
    shown: "1-9",
    short: Some("1-9"),
    full: "1-9",
    word: "switch workbench",
    group: Group::Act,
    idle: Idle::Workbench,
};

const ENVIRONMENTS: Key = Key {
    codes: &[KeyCode::Char('e')],
    shown: "e",
    short: Some("e"),
    full: "e",
    word: "environments",
    group: Group::Act,
    idle: Idle::DoesNothing,
};

const TERMINAL: Key = Key {
    codes: &[KeyCode::Char(SHELL.key)],
    shown: "t",
    short: Some("t"),
    full: "t",
    word: SHELL.hint,
    group: Group::Act,
    idle: Idle::DoesNothing,
};

const LEAVE: Key = Key {
    codes: &[KeyCode::Char(']'), KeyCode::Char('5')],
    shown: "Ctrl-]",
    short: Some("Ctrl-]"),
    full: "Ctrl-]",
    word: "leave (session stays open)",
    group: Group::Act,
    idle: Idle::DoesNothing,
};

const STOP: Key = Key {
    codes: &[KeyCode::Char('c')],
    shown: "Ctrl-C",
    short: None,
    full: "Ctrl-C",
    word: "stop a run, or quit",
    group: Group::Act,
    idle: Idle::DoesNothing,
};

const SIDES: Key = Key {
    codes: &[KeyCode::Left, KeyCode::Right],
    shown: "←/→",
    short: None,
    full: "←/→",
    word: "interface",
    group: Group::Move,
    idle: Idle::DoesNothing,
};

const REFRESH: Key = Key {
    codes: &[KeyCode::Char('r')],
    shown: "r",
    short: Some("r"),
    full: "r",
    word: "refresh",
    group: Group::Act,
    idle: Idle::DoesNothing,
};

const PANE: Key = Key {
    codes: &[KeyCode::Char('o')],
    shown: "o",
    short: Some("o"),
    full: "o",
    word: "pane",
    group: Group::Act,
    idle: Idle::DoesNothing,
};

const MENU: Key = Key {
    codes: &[KeyCode::Char('a'), KeyCode::Char(' ')],
    shown: "a",
    short: Some("a"),
    full: "a",
    word: "actions",
    group: Group::Act,
    idle: Idle::DoesNothing,
};

const HELP: Key = Key {
    codes: &[KeyCode::Char('?')],
    shown: "?",
    short: Some("?"),
    full: "?",
    word: "help",
    group: Group::Act,
    idle: Idle::DoesNothing,
};

const QUIT: Key = Key {
    codes: &[KeyCode::Char('q')],
    shown: "q",
    short: Some("q"),
    full: "q",
    word: "quit",
    group: Group::Act,
    idle: Idle::DoesNothing,
};

const fn watched(key: &Key) -> Watched {
    Watched {
        codes: key.codes,
        idle: key.idle,
    }
}

pub(crate) const KEYS: [Watched; 22] = [
    watched(&MOVE),
    watched(&PAGE),
    watched(&ENTER),
    watched(&ESC),
    watched(&TAB),
    watched(&BRACKETS),
    watched(&FILTER),
    watched(&PAUSE),
    watched(&DIFFERENCE),
    watched(&VIEW),
    watched(&WINDOW),
    watched(&ERROR),
    watched(&CLOSE),
    watched(&YES),
    watched(&DELETE),
    watched(&DIGITS),
    watched(&ENVIRONMENTS),
    watched(&TERMINAL),
    watched(&REFRESH),
    watched(&PANE),
    watched(&MENU),
    watched(&HELP),
];

pub(crate) fn key(code: KeyCode) -> Option<Watched> {
    KEYS.into_iter().find(|key| key.codes.contains(&code))
}

fn waits_for_enter(model: &Model, code: KeyCode) -> bool {
    let has_row = |place| rows(place, model, true).iter().any(|row| row.has_key(code));
    Place::of(model) == Place::Devices
        && !model.layer_open()
        && matches!(model.drawn_cursor(), Some(Cursor::Device(_)))
        && !has_row(Place::Devices)
        && has_row(Place::with_focus(model, Focus::Tabs))
}

fn tabs_under_the_run_pane(model: &Model) -> bool {
    model.focus() == Focus::Run
        && match model.workbench() {
            Workbench::Devices | Workbench::Observability => true,
            Workbench::Services => model.services_list_tabs(),
            Workbench::Lab => false,
        }
}

pub(crate) fn idle_text(model: &Model, code: KeyCode) -> Option<String> {
    if let KeyCode::Char(typed) = code {
        if waits_for_enter(model, code) {
            return Some(format!("to use {typed} in this tab, press Enter first"));
        }
    }
    let idle = key(code).map(|key| key.idle);
    if let Some(Idle::Text(text)) = idle {
        return Some(text.to_string());
    }
    if let Some(Idle::Tab) = idle {
        let tabs = model.focus() == Focus::List && model.services_list_tabs();
        let text = if model.layer_open() || tabs {
            "Tab and Shift-Tab change the tab where there are tabs"
        } else if tabs_under_the_run_pane(model) {
            "Esc folds the run pane; then Tab changes the tab"
        } else {
            "no tabs here"
        };
        return Some(text.to_string());
    }
    let KeyCode::Char(typed) = code else {
        return None;
    };
    Some(match idle {
        Some(Idle::InSonda(text)) if model.sonda_place() && !model.layer_open() => text.to_string(),
        Some(Idle::Workbench) if model.chooser() => {
            "choose an environment first; a number opens a workbench".to_string()
        }
        Some(Idle::Workbench) => {
            let workbenches = model.workbenches();
            let open = workbench_place(code)
                .is_some_and(|place| workbenches.get(place) == Some(&model.workbench()));
            if open && !model.layer_open() {
                format!("{typed} opens this workbench; it is open")
            } else {
                format!("the workbenches are 1 to {}", workbenches.len())
            }
        }
        _ => ACTIONS
            .iter()
            .chain([&SHELL])
            .find(|action| action.key == typed)
            .map_or_else(|| format!("{typed} does nothing here"), works_on),
    })
}

#[derive(Clone, Copy)]
pub(crate) struct Hint {
    key: &'static Key,
    word: &'static str,
}

impl Hint {
    pub(crate) fn text(self) -> String {
        format!("{} {}", self.key.shown, self.word)
    }

    pub(crate) fn entry(self) -> (String, &'static str) {
        (self.key.full.to_string(), self.word)
    }
}

const fn says(key: &'static Key, word: &'static str) -> Hint {
    Hint { key, word }
}

const fn own(key: &'static Key) -> Hint {
    says(key, key.word)
}

const SCROLLS: Hint = says(&MOVE, "scroll");
const SELECTS: Hint = says(&MOVE, "select");
pub(crate) const MORE: Hint = says(&MOVE, "more");
const FOCUSES: Hint = says(&TAB, "focus");
const NEXT_VIEW: Hint = says(&TAB, "next view");
const RUNS: Hint = says(&ENTER, "run");
const DETAILS: Hint = says(&ENTER, "details");
const SAYS_WHY: Hint = says(&ENTER, "why");
const OPENS_DEVICE: Hint = says(&ENTER, "open the device");
const TIME_WINDOW: Hint = says(&WINDOW, "time window");
const CANCELS: Hint = says(&ESC, "cancel");
pub(crate) const CLOSES: Hint = says(&ESC, "close");
pub(crate) const FOLDS: Hint = says(&ESC, "fold");
pub(crate) const OPENS_PANE: Hint = says(&PANE, "open");
const CLOSES_HELP: Hint = says(&HELP, "close");

pub(crate) const SWITCHER: [Hint; 2] = [own(&HELP), own(&QUIT)];
pub(crate) const FILTER_ENTRY: [Hint; 2] = [says(&ENTER, "keep"), says(&ESC, "clear")];
pub(crate) const LAST_ENTRY: [Hint; 2] = [RUNS, CANCELS];
pub(crate) const NEXT_ENTRY: [Hint; 2] = [says(&ENTER, "next"), CANCELS];
pub(crate) const MENU_LINE: [Hint; 3] = [SELECTS, RUNS, CLOSES];
pub(crate) const QUESTION_LINE: [Hint; 2] = [own(&YES), says(&ESC, "no")];

fn now<const N: usize>(hints: [(bool, Hint); N]) -> Vec<Hint> {
    hints
        .into_iter()
        .filter(|(named, _)| *named)
        .map(|(_, hint)| hint)
        .collect()
}

fn texts(hints: Vec<Hint>) -> Vec<String> {
    hints.into_iter().map(Hint::text).collect()
}

fn flap_hints(picks: bool) -> Vec<Hint> {
    now([
        (true, says(&TAB, "next")),
        (picks, own(&SIDES)),
        (true, RUNS),
        (true, CANCELS),
    ])
}

pub(crate) fn flap_line(picks: bool) -> Vec<String> {
    texts(flap_hints(picks))
}

fn help_hints(model: &Model) -> Vec<Hint> {
    now([
        (model.help_can_scroll(), MORE),
        (!model.help_all(), says(&HELP, "all keys")),
        (model.help_all(), CLOSES_HELP),
        (true, CLOSES),
    ])
}

pub(crate) fn help_line(model: &Model) -> Vec<String> {
    texts(help_hints(model))
}

pub(crate) fn sonda_line(steps: bool, selected: bool) -> Vec<String> {
    texts(now([
        (true, own(&QUIT)),
        (steps, SELECTS),
        (true, own(&REFRESH)),
        (true, own(&LOAD)),
        (selected, own(&DELETE)),
    ]))
}

pub(crate) struct Listed {
    pub(crate) hint: Hint,
    pub(crate) needs: &'static [Need],
    pub(crate) template: bool,
}

const fn listed_with(hint: Hint, needs: &'static [Need]) -> Listed {
    Listed {
        hint,
        needs,
        template: false,
    }
}

const fn always(hint: Hint) -> Listed {
    listed_with(hint, &[])
}

const fn templated(hint: Hint) -> Listed {
    Listed {
        template: true,
        ..listed_with(hint, NODE_DEVICE)
    }
}

const OTHER_TAB: Listed = always(says(&BRACKETS, "other tab"));
const REFRESHES: Listed = always(says(&REFRESH, "refresh now"));
const RUN_PANE: Listed = always(says(&PANE, "run pane"));
const FOLLOWS: Hint = says(&PAUSE, "follow/pause logs");
const GOES_BACK: Listed = always(says(&ESC, "close/clear/back"));
const LOGS: &[Need] = &[Need::Service(Service::Logs)];
const VIEWS: &[Need] = &[Need::AnyOf(&[
    Need::Service(Service::Alerts),
    Need::Service(Service::Logs),
    Need::Service(Service::Metrics),
])];

const HELP_SERVICES: [Listed; 12] = [
    always(own(&TAB)),
    always(own(&MOVE)),
    OTHER_TAB,
    listed_with(says(&ENTER, "open the row"), &[Need::NoComposeServices]),
    listed_with(says(&ENTER, "open row or logs"), &[Need::ComposeServices]),
    always(own(&FILTER)),
    REFRESHES,
    listed_with(FOLLOWS, &[Need::ComposeServices]),
    RUN_PANE,
    always(own(&ERROR)),
    always(CLOSES_HELP),
    GOES_BACK,
];

const HELP_DEVICES: [Listed; 15] = [
    always(own(&TAB)),
    always(own(&MOVE)),
    OTHER_TAB,
    listed_with(says(&TERMINAL, "type in terminal"), NODE_DEVICE),
    templated(says(&VIEW, "intended or running config")),
    templated(own(&DIFFERENCE)),
    listed_with(
        TIME_WINDOW,
        &[Need::AnyOf(&[
            Need::Service(Service::Alerts),
            Need::Service(Service::Logs),
            Need::Service(Service::Metrics),
            Need::Service(Service::Flows),
        ])],
    ),
    always(own(&ERROR)),
    GOES_BACK,
    listed_with(
        says(&ENTER, "open / pick alert"),
        &[Need::AnyOf(&[
            Need::Devices,
            Need::Service(Service::Alerts),
        ])],
    ),
    always(own(&FILTER)),
    REFRESHES,
    listed_with(FOLLOWS, LOGS),
    RUN_PANE,
    always(CLOSES_HELP),
];

const HELP_LAB: [Listed; 7] = [
    always(says(&TAB, "focus next pane")),
    always(own(&MOVE)),
    REFRESHES,
    RUN_PANE,
    always(own(&ERROR)),
    always(CLOSES_HELP),
    always(says(&ESC, "close/fold/back")),
];

const HELP_OBSERVABILITY: [Listed; 11] = [
    always(NEXT_VIEW),
    listed_with(own(&MOVE), VIEWS),
    always(says(&BRACKETS, "other view")),
    listed_with(own(&FILTER), VIEWS),
    listed_with(OPENS_DEVICE, VIEWS),
    REFRESHES,
    listed_with(FOLLOWS, LOGS),
    RUN_PANE,
    always(own(&ERROR)),
    GOES_BACK,
    always(CLOSES_HELP),
];

const HELP_CHOOSER: [Hint; 4] = [
    says(&MOVE, "select a row"),
    says(&ENTER, "open it"),
    own(&QUIT),
    CLOSES_HELP,
];

pub(crate) fn help_table(workbench: Workbench) -> &'static [Listed] {
    match workbench {
        Workbench::Devices => &HELP_DEVICES,
        Workbench::Services => &HELP_SERVICES,
        Workbench::Lab => &HELP_LAB,
        Workbench::Observability => &HELP_OBSERVABILITY,
    }
}

pub(crate) const HELP_PAGE: &str = "PgUp PgDn  move a page where j and k move";
pub(crate) const HELP_RUN: &str = "run pane, after o: j/k scroll  f follow  Esc fold";
pub(crate) const HELP_MARK: &str = "↑3 ↓13   3 rows hidden above, 13 below";
const HELP_ALERTS: &str = "alerts box: Enter picks the device, opens its timeline";
const HELP_SONDA: &str = "sonda tab: Enter details  n load  d delete  r refresh";

pub(crate) fn help_note(workbench: Workbench) -> Option<(&'static str, &'static [Need])> {
    match workbench {
        Workbench::Devices => Some((HELP_ALERTS, &[Need::Service(Service::Alerts)])),
        Workbench::Services => Some((HELP_SONDA, &[Need::Service(Service::Sonda)])),
        Workbench::Lab | Workbench::Observability => None,
    }
}

pub(crate) fn full_help(model: &Model, digits: String) -> Vec<(String, &'static str)> {
    if model.chooser() {
        let back = model.chooser_reopened().then_some(own(&ESC));
        return HELP_CHOOSER
            .into_iter()
            .chain(back)
            .chain(model.error().map(|_| own(&ERROR)))
            .filter_map(|hint| Some((hint.key.short?.to_string(), hint.word)))
            .collect();
    }
    let workbench = model.workbench();
    let fixed = help_table(workbench)
        .iter()
        .filter(|row| model.has(row.needs) && (!row.template || model.has_template()))
        .map(|row| row.hint.entry());
    let actions = ACTIONS
        .iter()
        .filter(|action| action.workbench == workbench && model.has(&action.row.needs()))
        .map(|action| (action.key.to_string(), action.hint));
    let quit = if model.lab_with_nodes() {
        "quit; asks if busy"
    } else {
        "quit; asks in a run"
    };
    [(digits, DIGITS.word), own(&ENVIRONMENTS).entry()]
        .into_iter()
        .chain(fixed)
        .chain(actions)
        .chain([says(&QUIT, quit).entry(), own(&STOP).entry()])
        .collect()
}

enum Source {
    Key(&'static Key),
    Action(&'static Action),
}

pub(crate) struct Row {
    source: Source,
    word: &'static str,
    line: bool,
    help: bool,
}

impl Row {
    fn action(action: &'static Action) -> Row {
        Row {
            source: Source::Action(action),
            word: action.hint,
            line: true,
            help: true,
        }
    }

    fn unnamed(self) -> Row {
        Row {
            line: false,
            help: false,
            ..self
        }
    }

    fn same_key(&self, other: &Row) -> bool {
        match (&self.source, &other.source) {
            (Source::Key(key), Source::Key(other)) => key.codes == other.codes,
            _ => false,
        }
    }

    fn has_key(&self, code: KeyCode) -> bool {
        match self.source {
            Source::Key(key) => key.codes.contains(&code),
            Source::Action(action) => KeyCode::Char(action.key) == code,
        }
    }

    pub(crate) fn group(&self) -> Group {
        match self.source {
            Source::Key(key) => key.group,
            Source::Action(_) => Group::Act,
        }
    }

    pub(crate) fn line_text(&self) -> Option<String> {
        let key = match self.source {
            Source::Key(key) => key.shown.to_string(),
            Source::Action(action) => action.key.to_string(),
        };
        self.line.then(|| format!("{key} {}", self.word))
    }

    pub(crate) fn help_text(&self) -> Option<String> {
        let key = match self.source {
            Source::Key(key) => key.short?.to_string(),
            Source::Action(action) => action.key.to_string(),
        };
        self.help.then(|| format!("{key} {}", self.word))
    }
}

fn worded(key: &'static Key, word: &'static str, named: bool) -> Row {
    Row {
        source: Source::Key(key),
        word,
        line: named,
        help: named && key.short.is_some(),
    }
}

fn named(key: &'static Key, named: bool) -> Row {
    worded(key, key.word, named)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Chooser,
    Run,
    Lab,
    Alerts,
    Metrics,
    LabLogs,
    Services,
    ServiceOverview,
    ServiceLogs,
    Sonda,
    SondaDetails,
    Devices,
    DeviceOverview,
    Interfaces,
    Timeline,
    TimelineEntry,
    DeviceLogs,
    Config,
    Terminal,
}

impl Place {
    pub(crate) fn of(model: &Model) -> Place {
        Place::with_focus(model, model.focus())
    }

    fn with_focus(model: &Model, focus: Focus) -> Place {
        if model.chooser() {
            return Place::Chooser;
        }
        match (model.workbench(), focus, model.tab()) {
            (_, Focus::Run, _) => Place::Run,
            (Workbench::Lab, ..) => Place::Lab,
            (Workbench::Observability, _, Tab::Logs) => Place::LabLogs,
            (Workbench::Observability, _, Tab::Metrics) => Place::Metrics,
            (Workbench::Observability, ..) => Place::Alerts,
            (Workbench::Services, Focus::List, _) => Place::Services,
            (Workbench::Services, Focus::Lines, _) => Place::SondaDetails,
            (Workbench::Devices, Focus::List, _) => Place::Devices,
            (_, Focus::Tabs, Tab::Terminal) => Place::Terminal,
            (Workbench::Services, Focus::Tabs, Tab::Logs) => Place::ServiceLogs,
            (Workbench::Services, Focus::Tabs, Tab::Sonda) => Place::Sonda,
            (
                Workbench::Services,
                Focus::Tabs,
                Tab::Overview
                | Tab::Interfaces
                | Tab::Config
                | Tab::Timeline
                | Tab::Alerts
                | Tab::Metrics,
            ) => Place::ServiceOverview,
            (Workbench::Devices, Focus::Tabs, Tab::Timeline) if model.popup() => {
                Place::TimelineEntry
            }
            (Workbench::Devices, Focus::Tabs, Tab::Timeline) => Place::Timeline,
            (Workbench::Devices, Focus::Tabs, Tab::Logs) => Place::DeviceLogs,
            (Workbench::Devices, Focus::Tabs, Tab::Config) => Place::Config,
            (Workbench::Devices, _, Tab::Interfaces) => Place::Interfaces,
            (Workbench::Devices, ..) => Place::DeviceOverview,
        }
    }
}

pub(crate) fn rows(place: Place, model: &Model, wide: bool) -> Vec<Row> {
    let mut rows: Vec<Row> = match place {
        Place::Chooser => [
            worded(&MOVE, SELECTS.word, true),
            worded(
                &ENTER,
                if model.on_refused_row() {
                    SAYS_WHY.word
                } else {
                    ENTER.word
                },
                true,
            ),
            way_back(model, ESC.word, model.chooser_reopened()),
            named(&QUIT, true),
        ]
        .into_iter()
        .chain(model.error().map(|_| named(&ERROR, false)))
        .collect(),
        Place::Run => vec![
            worded(&MOVE, SCROLLS.word, model.run_can_scroll()),
            named(&PAUSE, model.run_can_follow()),
            worded(&TAB, FOCUSES.word, model.workbench() == Workbench::Lab),
            way_back(model, FOLDS.word, true),
        ],
        Place::Lab => [
            worded(&TAB, FOCUSES.word, true),
            named(&MOVE, model.lab_pane_can_step()),
            Row {
                line: false,
                ..worded(&ENTER, "next pane", model.lab_goes_in())
            },
        ]
        .into_iter()
        .chain(offered(model))
        .chain([named(&REFRESH, true), named(&PANE, true)])
        .collect(),
        Place::Alerts => observability(
            model,
            listed(
                model.alerts_can_step(),
                model.alerts_listed(),
                model.alert_opens().is_some(),
            ),
        ),
        Place::Metrics => observability(
            model,
            listed(
                model.metrics_can_step(),
                model.metrics_listed(),
                model.marked_metrics_device().is_some(),
            ),
        ),
        Place::LabLogs => observability(
            model,
            vec![
                pause(model.lab_logs().1, model.lab_can_pause()),
                named(&MOVE, model.lab_can_move()),
                named(&FILTER, model.lab_can_filter()),
                open_the_device(model.lab_enter_device().is_some()),
                other_view(),
            ],
        ),
        Place::Services => [
            named(&TAB, model.services_list_tabs()),
            named(&ENTER, model.stack_drawn().is_some()),
            named(&MOVE, model.services_can_step()),
            named(&ENVIRONMENTS, true),
            named(&REFRESH, true),
            named(&PAUSE, false),
        ]
        .into_iter()
        .chain(offered(model))
        .collect(),
        Place::ServiceOverview => [
            named(&TAB, model.tab_line_shown()),
            named(&MOVE, model.services_can_step()),
            named(&BRACKETS, model.tab_line_shown()),
            worded(&ENTER, "logs", model.can_open_logs()),
            esc(model, ESC.word),
            named(&PAUSE, false),
        ]
        .into_iter()
        .chain(offered(model))
        .collect(),
        Place::ServiceLogs => {
            std::iter::once(pause(model.logs_following(), model.logs_can_pause()))
                .chain(pane(model, model.logs_open(), model.logs_can_scroll()))
                .chain(offered(model))
                .collect()
        }
        Place::Sonda => [
            worded(&ENTER, DETAILS.word, true),
            named(&TAB, model.tab_line_shown()),
            named(&MOVE, false),
            named(&BRACKETS, false),
        ]
        .into_iter()
        .chain(offered(model))
        .chain(scenario(model))
        .collect(),
        Place::SondaDetails => [
            named(&TAB, model.tab_line_shown()),
            named(&MOVE, model.sonda().details_can_scroll()),
            named(&BRACKETS, false),
        ]
        .into_iter()
        .chain(offered(model))
        .chain(scenario(model))
        .collect(),
        Place::Devices => [
            named(&TAB, true),
            named(&MOVE, model.devices_can_step()),
            named(&FILTER, true),
            named(&ENTER, model.cursor_opens().is_some()),
            named(&REFRESH, true),
        ]
        .into_iter()
        .chain(offered(model))
        .chain([terminal(model)])
        .collect(),
        Place::DeviceOverview => device_tab(model, model.overview_can_scroll(), false)
            .into_iter()
            .chain([named(&WINDOW, true)])
            .chain(offered(model))
            .chain([terminal(model)])
            .collect(),
        Place::Interfaces => {
            let interface = |action: &Action| action.row == actions::Row::Interface;
            let mut offered: Vec<&'static Action> = offered_actions(model).collect();
            offered.sort_by_key(|action| !interface(action));
            let brackets = offered.first().is_none_or(|action| !interface(action));
            device_tab(model, model.interfaces_can_step(), brackets)
                .into_iter()
                .chain(offered.into_iter().map(Row::action))
                .chain([terminal(model)])
                .collect()
        }
        Place::Timeline => [
            named(&MOVE, model.timeline_can_step()),
            worded(&ENTER, "full text", model.timeline_opens()),
            named(&WINDOW, true),
            named(&BRACKETS, true),
            esc(model, ESC.word),
        ]
        .into_iter()
        .chain(offered(model))
        .chain([terminal(model)])
        .collect(),
        Place::TimelineEntry => [
            named(&MOVE, model.popup_can_scroll()),
            way_back(model, CLOSES.word, true),
            named(&WINDOW, false),
            named(&BRACKETS, false),
            named(&TERMINAL, false),
        ]
        .into_iter()
        .chain(offered(model).map(Row::unnamed))
        .collect(),
        Place::DeviceLogs => std::iter::once(pause(
            model.device_logs_following(),
            model.device_logs_can_pause(),
        ))
        .chain(pane(model, true, model.device_logs_can_scroll()))
        .chain(offered(model))
        .chain([terminal(model)])
        .collect(),
        Place::Config => {
            let (jumps, scrolls) = model.config_moves();
            let view = if jumps.is_some() {
                "running"
            } else {
                VIEW.word
            };
            let difference = if wide { DIFFERENCE.word } else { "difference" };
            [
                worded(&VIEW, view, jumps.is_some() || model.has_template()),
                worded(&DIFFERENCE, difference, jumps == Some(true)),
            ]
            .into_iter()
            .chain(pane(model, true, scrolls))
            .chain(offered(model))
            .chain([terminal(model)])
            .collect()
        }
        Place::Terminal => {
            let session = model.drawn_session();
            session_rows(
                session.map(|session| session.state),
                model.can_type_in_terminal(),
                session.is_some_and(|session| session.can_scroll()),
            )
            .into_iter()
            .chain([named(&BRACKETS, session.is_none() || !model.in_session())])
            .chain(offered(model).map(Row::unnamed))
            .collect()
        }
    };
    let workbench = (place != Place::Chooser).then(|| on_every_workbench(model));
    for shared in workbench.into_iter().flatten().chain(everywhere()) {
        if !rows.iter().any(|row| row.same_key(&shared)) {
            rows.push(shared);
        }
    }
    rows.extend(ending(model));
    rows
}

fn on_every_workbench(model: &Model) -> [Row; 7] {
    [
        named(&DIGITS, false),
        named(&ENVIRONMENTS, false),
        named(&ERROR, false),
        named(&REFRESH, false),
        named(&PANE, false),
        named(&TAB, false),
        way_back(model, ESC.word, false),
    ]
}

fn everywhere() -> [Row; 2] {
    [named(&PAGE, false), named(&QUIT, false)]
}

pub(crate) fn ending(model: &Model) -> [Row; 2] {
    let line = !model.in_session();
    [
        Row {
            line,
            ..named(&MENU, model.focus() != Focus::Run)
        },
        Row {
            line,
            ..named(&HELP, false)
        },
    ]
}

pub(crate) fn logs_word(model: &Model) -> &'static str {
    let logs = named(&PAUSE, false);
    rows(Place::of(model), model, true)
        .into_iter()
        .find(|row| row.same_key(&logs))
        .unwrap_or(logs)
        .word
}

pub(crate) fn session_word(state: State) -> &'static str {
    if state.marked() {
        TERMINAL.word
    } else {
        "connect again"
    }
}

pub(crate) fn session_rows(state: Option<State>, can_type: bool, can_scroll: bool) -> [Row; 4] {
    let typed = state.is_some_and(|state| state.typed());
    let open = state.is_some_and(|state| state.marked());
    let word = state.map_or(TERMINAL.word, session_word);
    [
        named(&LEAVE, typed),
        worded(&TERMINAL, word, can_type && !typed),
        worded(&MOVE, SCROLLS.word, can_scroll && !typed),
        named(&CLOSE, open && !typed),
    ]
}

fn offered_actions(model: &Model) -> impl Iterator<Item = &'static Action> + '_ {
    ACTIONS
        .iter()
        .filter(|action| action.workbench == model.workbench())
        .filter(|action| {
            model
                .action_target(action.row)
                .is_some_and(|target| arguments(action, &target, model).is_some())
        })
}

fn offered(model: &Model) -> impl Iterator<Item = Row> + '_ {
    offered_actions(model).map(Row::action)
}

fn way_back(model: &Model, word: &'static str, line: bool) -> Row {
    Row {
        line,
        ..worded(&ESC, word, model.can_go_out())
    }
}

fn esc(model: &Model, word: &'static str) -> Row {
    way_back(
        model,
        if model.run_pane() { FOLDS.word } else { word },
        true,
    )
}

fn terminal(model: &Model) -> Row {
    worded(&TERMINAL, "terminal", model.can_type_in_terminal())
}

fn pause(following: bool, named: bool) -> Row {
    let word = if following { "pause" } else { PAUSE.word };
    worded(&PAUSE, word, named)
}

fn scenario(model: &Model) -> [Row; 3] {
    [
        named(&LOAD, true),
        named(&DELETE, model.sonda().selected().is_some()),
        named(&REFRESH, true),
    ]
}

fn device_tab(model: &Model, steps: bool, brackets: bool) -> [Row; 4] {
    [
        named(&TAB, model.tab_line_shown()),
        named(&MOVE, steps),
        named(&BRACKETS, brackets && model.tab_line_shown()),
        esc(model, ESC.word),
    ]
}

fn pane(model: &Model, filters: bool, scrolls: bool) -> [Row; 4] {
    [
        named(&FILTER, filters),
        worded(&MOVE, SCROLLS.word, scrolls),
        named(&BRACKETS, model.tab_line_shown()),
        esc(model, "back to list"),
    ]
}

fn observability(model: &Model, view: Vec<Row>) -> Vec<Row> {
    [
        worded(&TAB, NEXT_VIEW.word, true),
        worded(&WINDOW, TIME_WINDOW.word, true),
    ]
    .into_iter()
    .chain(view)
    .chain([named(&REFRESH, true)])
    .chain(offered(model))
    .collect()
}

fn listed(steps: bool, listed: bool, opens: bool) -> Vec<Row> {
    vec![
        named(&MOVE, steps),
        named(&FILTER, listed),
        other_view(),
        open_the_device(opens),
    ]
}

fn other_view() -> Row {
    worded(&BRACKETS, "view", true)
}

fn open_the_device(opens: bool) -> Row {
    worded(&ENTER, OPENS_DEVICE.word, opens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Debug;

    use crossterm::event::{KeyEvent, KeyModifiers};

    use crate::data::Prompt;
    use crate::screen::tests::compared_states;
    use crate::screen::{help_text, key_line};
    use crate::shell::tests::{
        alert, answer_to, chooser, code, devices_model, environment_located, every_key,
        every_service_up, fixture, lab_devices_model, nodes_model, sonda_tab,
        with_an_error_and_the_run_pane, Scene,
    };
    use crate::shell::Update;

    #[test]
    fn the_bottom_line_the_short_help_and_the_full_help_say_the_word_of_the_key() {
        let devices: fn() -> Model = || {
            let mut model = lab_devices_model();
            model.apply(every_service_up(0));
            let fired = alert("nobs-t-srl1", "a00", "2026-11-09T13:59:00Z");
            model.apply(Update::Alerts(Ok(vec![fired])));
            let intended = Ok("set / a b on\n".to_string());
            model.apply(Update::Intended(vec![(
                "nobs-t-srl1".to_string(),
                intended,
                None,
            )]));
            model
        };
        let lab: fn() -> Model = || nodes_model(&fixture("book-lab"));
        let first_chooser: fn() -> Model = || chooser(&["nobs-t-packt"]);
        let open = ["Enter open", "→ l Enter open"];
        let details = ["Enter details", "→ l Enter details"];
        let alert_opens = ["Enter open the device", "→ l Enter open the device"];
        let next_tab = ["Tab next tab"; 2];
        let next_view = ["Tab next view"; 2];
        let back = ["Esc back", "← h Esc back"];
        let to_list = ["Esc back to list", "← h Esc back to list"];
        let typing = ["t type in the terminal"; 2];
        let up = "Esc  close/clear/back";
        let row = "Enter  open row or logs";
        let cases = [
            (
                Place::Chooser,
                first_chooser,
                "",
                open,
                "→ l Enter  open it",
            ),
            (Place::Run, devices, "o", ["Esc fold", "← h Esc fold"], up),
            (
                Place::Lab,
                lab,
                "",
                ["Tab focus"; 2],
                "Tab  focus next pane",
            ),
            (
                Place::Alerts,
                devices,
                "4",
                alert_opens,
                "Enter  open the device",
            ),
            (Place::LabLogs, devices, "4]", next_view, "Tab  next view"),
            (Place::Metrics, devices, "4]]", next_view, "Tab  next view"),
            (Place::Services, devices, "2", open, row),
            (
                Place::ServiceOverview,
                devices,
                "2\n",
                ["Enter logs", "→ l Enter logs"],
                row,
            ),
            (Place::ServiceLogs, devices, "2\n\n", to_list, up),
            (Place::Sonda, sonda_tab, "", details, "Enter  open the row"),
            (
                Place::SondaDetails,
                sonda_tab,
                "\n",
                ["r refresh"; 2],
                "r  refresh now",
            ),
            (Place::Devices, devices, "", ["/ filter"; 2], "/  filter"),
            (Place::DeviceOverview, devices, "\n", back, up),
            (Place::Interfaces, devices, "\n]", next_tab, "Tab  next tab"),
            (
                Place::Config,
                devices,
                "\n]]",
                ["v running"; 2],
                "v  intended or running config",
            ),
            (
                Place::Timeline,
                devices,
                "\n]]]",
                ["- + window"; 2],
                "- +  time window",
            ),
            (
                Place::TimelineEntry,
                devices,
                "\n]]]\n",
                ["Esc close", "← h Esc close"],
                up,
            ),
            (Place::DeviceLogs, devices, "\n]]]]", to_list, up),
            (
                Place::Terminal,
                devices,
                "\n]]]]]",
                typing,
                "t  type in terminal",
            ),
        ];
        let mut wrong = Vec::new();
        for (place, build, keys, [line, short], full) in cases {
            let mut model = build();
            for typed in keys.chars() {
                let pressed = match typed {
                    '\n' => KeyCode::Enter,
                    _ => KeyCode::Char(typed),
                };
                code(&mut model, pressed);
            }
            assert_eq!(Place::of(&model), place);
            let bottom = key_line(&model, 100).concat();
            let bottom = bottom.trim().split("  ").map(String::from).collect();
            code(&mut model, KeyCode::Char('?'));
            let now = help_text(&model);
            code(&mut model, KeyCode::Char('?'));
            for (text, wanted, shown) in [
                ("bottom line", line.to_string(), bottom),
                ("short help", format!("  {short}"), now),
                ("full help", full.to_string(), help_text(&model)),
            ] {
                if !shown.contains(&wanted) {
                    wrong.push(format!("{place:?}, {text}: no {wanted:?} in {shown:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    macro_rules! every {
        ($($place:ident)*) => {
            const PLACES: &[Place] = &[$(Place::$place),*];
            const _: fn(Place) = |place| match place {
                $(Place::$place => {})*
            };
        };
    }

    every! {
        Chooser Run Lab Alerts Metrics LabLogs Services ServiceOverview ServiceLogs Sonda
        SondaDetails Devices DeviceOverview Interfaces Timeline TimelineEntry DeviceLogs Config
        Terminal
    }

    const NAMED_KEYS: [KeyCode; 16] = [
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Enter,
        KeyCode::Esc,
        KeyCode::Tab,
        KeyCode::BackTab,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Backspace,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::Insert,
        KeyCode::Delete,
        KeyCode::F(1),
    ];

    type Codes = (String, Vec<KeyCode>);
    type Exception<K> = (&'static [&'static str], &'static [K], &'static str);

    struct Holder {
        name: String,
        keys: Vec<Codes>,
        modifiers: KeyModifiers,
        takes: fn(&Model, &Answer, KeyCode) -> bool,
    }

    fn codes(row: &Row) -> Codes {
        match row.source {
            Source::Key(key) => (key.full.to_string(), key.codes.to_vec()),
            Source::Action(action) => (action.key.to_string(), vec![KeyCode::Char(action.key)]),
        }
    }

    fn way_back_of(code: KeyCode) -> Option<KeyCode> {
        [
            (KeyCode::Char('j'), KeyCode::Char('k')),
            (KeyCode::Down, KeyCode::Up),
            (KeyCode::PageDown, KeyCode::PageUp),
            (KeyCode::Char('n'), KeyCode::Char('N')),
            (KeyCode::Tab, KeyCode::BackTab),
            (KeyCode::Right, KeyCode::Left),
        ]
        .into_iter()
        .find_map(|(there, back)| match code {
            _ if code == there => Some(back),
            _ if code == back => Some(there),
            _ => None,
        })
    }

    fn place_of(model: &Model) -> Holder {
        let place = Place::of(model);
        let name = match (place, model.workbench()) {
            (Place::Terminal, Workbench::Services) => SERVICE_TERMINAL.to_string(),
            _ => format!("{place:?}"),
        };
        Holder {
            name,
            keys: rows(place, model, true).iter().map(codes).collect(),
            modifiers: KeyModifiers::NONE,
            takes: |_, answer, _| matches!(answer, Answer::Did(_)),
        }
    }

    fn mode_of(model: &Model) -> Option<Holder> {
        let yes = vec![("y".to_string(), YES.codes.to_vec())];
        let of = |hints: &[Hint]| -> Vec<Codes> {
            hints
                .iter()
                .map(|hint| (hint.key.full.to_string(), hint.key.codes.to_vec()))
                .collect()
        };
        let mode = |name: &str, keys, takes| {
            Some(Holder {
                name: name.to_string(),
                keys,
                modifiers: KeyModifiers::NONE,
                takes,
            })
        };
        let overlay = |name, hints: &[Hint]| {
            let mut keys = of(hints);
            keys.extend(everywhere().iter().map(codes));
            mode(name, keys, |_, answer, _| !matches!(answer, Answer::Idle))
        };
        let entry = |name, hints: &[Hint]| {
            mode(name, of(hints), |_, answer, code| {
                !matches!(answer, Answer::Idle) && !matches!(code, KeyCode::Char(_))
            })
        };
        let sends: fn(&Model, &Answer, KeyCode) -> bool =
            |_, answer, _| matches!(answer, Answer::Did(commands) if !commands.is_empty());
        if model.in_session() {
            return Some(Holder {
                name: "session".to_string(),
                keys: of(&[own(&LEAVE)]),
                modifiers: KeyModifiers::CONTROL,
                takes: |model, _, _| !model.in_session(),
            });
        }
        if model.question().is_some() {
            return mode("question", yes, sends);
        }
        if model.help() {
            return overlay("help", &help_hints(model));
        }
        if model.menu().is_some() {
            return overlay("menu", &MENU_LINE);
        }
        if let Some(form) = model.flap_form() {
            return entry("flap", &flap_hints(form.picks()));
        }
        if model.typed_filter().is_some() {
            return entry("filter", &FILTER_ENTRY);
        }
        if model.typing() {
            return entry("entry", &LAST_ENTRY);
        }
        match model.sonda().prompt() {
            _ if model.chooser() || !model.sonda_place() => None,
            Prompt::None => None,
            Prompt::Path(_) => entry("sonda path", &[]),
            Prompt::Load(_) | Prompt::Delete(_) => mode("sonda question", yes, sends),
        }
    }

    fn in_order(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names.dedup();
        names
    }

    fn excepted<K: Debug>(exceptions: &[Exception<K>], names: &[String]) -> Vec<String> {
        let mut found = Vec::new();
        for (holders, keys, _) in exceptions {
            for name in names.iter().filter(|name| holders.contains(&name.as_str())) {
                found.extend(keys.iter().map(|key| format!("{name} {key:?}")));
            }
        }
        in_order(found)
    }

    fn guarded_states() -> impl Iterator<Item = Scene> {
        let after = |name: &str, build: fn() -> Model, typed: char| Scene {
            name: name.to_string(),
            build: Box::new(move || {
                let mut model = build();
                code(&mut model, KeyCode::Char(typed));
                model
            }),
            size: (100, 30),
        };
        let lab: fn() -> Model = || nodes_model(&fixture("book-lab"));
        let devices: fn() -> Model = || devices_model(environment_located("infrahub"));
        compared_states().into_iter().chain([
            after("run pane, lab", lab, 'o'),
            after("a flap form that picks the interface", devices, 'F'),
        ])
    }

    fn assert_rows_and_handlers_agree(
        names: &[String],
        holder: fn(&Model) -> Option<Holder>,
        without_row: &[Exception<KeyCode>],
        without_handler: &[Exception<KeyCode>],
    ) {
        let mut reached: Vec<String> = Vec::new();
        let mut taken: Vec<(String, KeyCode)> = Vec::new();
        let mut unnamed: Vec<String> = Vec::new();
        let mut listed: Vec<(String, Codes)> = Vec::new();
        let action_key = |code: KeyCode| {
            let mut actions = ACTIONS.iter().chain([&SHELL]).chain(&SONDA_ACTIONS);
            actions.any(|action| KeyCode::Char(action.key) == code)
        };
        for state in guarded_states() {
            let settled = state.settled();
            let Some(name) = holder(&settled)
                .map(|held| held.name)
                .filter(|name| names.contains(name))
            else {
                continue;
            };
            let in_place = mode_of(&settled).is_none();
            let first = !reached.contains(&name);
            for troubled in [Some(false), first.then_some(true)].into_iter().flatten() {
                let fresh = || {
                    if troubled {
                        with_an_error_and_the_run_pane(state.settled())
                    } else {
                        state.settled()
                    }
                };
                let mut model = fresh();
                let held = holder(&model).unwrap();
                let named = |code| held.keys.iter().any(|(_, codes)| codes.contains(&code));
                for pressed in (' '..='~').map(KeyCode::Char).chain(NAMED_KEYS) {
                    let mut untouched = true;
                    for code in [Some(pressed), way_back_of(pressed)].into_iter().flatten() {
                        if holder(&model).is_none_or(|now| now.name != name) {
                            break;
                        }
                        let answer = answer_to(&mut model, KeyEvent::new(code, held.modifiers));
                        let takes = (held.takes)(&model, &answer, code);
                        let says =
                            in_place && matches!(answer, Answer::Said(_)) && !action_key(code);
                        if (takes || says) && !named(code) {
                            unnamed.push(format!("{name} {code:?}"));
                        }
                        if takes {
                            taken.push((name.clone(), code));
                        }
                        if matches!(answer, Answer::Idle) {
                            break;
                        }
                        untouched = false;
                    }
                    if !untouched {
                        model = fresh();
                    }
                }
                listed.extend(held.keys.into_iter().map(|key| (name.clone(), key)));
            }
            reached.push(name);
        }
        let mut unhandled: Vec<String> = Vec::new();
        for (name, (shown, codes)) in &listed {
            let takes = |code: &KeyCode| taken.contains(&(name.clone(), *code));
            if *shown == DIGITS.full && codes.iter().any(takes) {
                continue;
            }
            let silent = codes.iter().filter(|code| !takes(code));
            unhandled.extend(silent.map(|code| format!("{name} {code:?}")));
        }
        assert_eq!(in_order(reached), in_order(names.to_vec()), "reached");
        assert_eq!(
            in_order(unnamed),
            excepted(without_row, names),
            "keys that work without a row, and the exceptions"
        );
        assert_eq!(
            in_order(unhandled),
            excepted(without_handler, names),
            "keys of a row that no handler takes, and the exceptions"
        );
    }

    const PLACE_PARTS: usize = 4;
    const SERVICE_TERMINAL: &str = "Terminal of a service";

    fn assert_places_agree(part: usize) {
        let places: Vec<String> = PLACES
            .iter()
            .map(|place| format!("{place:?}"))
            .chain([SERVICE_TERMINAL.to_string()])
            .collect();
        let without_handler: [Exception<KeyCode>; 2] = [
            (
                &["Run"],
                &[KeyCode::Char(' ')],
                "space opens the menu everywhere but in the run pane, a does there too",
            ),
            (
                &["Terminal", SERVICE_TERMINAL],
                &[KeyCode::Char('5')],
                "Ctrl-] can arrive as Ctrl-5, which only a typed session takes",
            ),
        ];
        let mut excepted = without_handler.iter().flat_map(|(names, ..)| *names);
        assert!(excepted.all(|name| places.iter().any(|place| place == name)));
        let of_part: Vec<String> = places.into_iter().skip(part).step_by(PLACE_PARTS).collect();
        assert_rows_and_handlers_agree(
            &of_part,
            |model| mode_of(model).is_none().then(|| place_of(model)),
            &[],
            &without_handler,
        );
    }

    #[test]
    fn every_key_a_place_takes_has_a_row_and_every_row_has_a_handler_part_0() {
        assert_places_agree(0);
    }

    #[test]
    fn every_key_a_place_takes_has_a_row_and_every_row_has_a_handler_part_1() {
        assert_places_agree(1);
    }

    #[test]
    fn every_key_a_place_takes_has_a_row_and_every_row_has_a_handler_part_2() {
        assert_places_agree(2);
    }

    #[test]
    fn every_key_a_place_takes_has_a_row_and_every_row_has_a_handler_part_3() {
        assert_places_agree(3);
    }

    #[test]
    fn every_key_a_mode_takes_is_named_and_every_named_key_has_a_handler() {
        let modes = [
            "session",
            "question",
            "help",
            "menu",
            "flap",
            "filter",
            "entry",
            "sonda path",
            "sonda question",
        ]
        .map(String::from);
        assert_rows_and_handlers_agree(
            &modes,
            mode_of,
            &[
                (
                    &["flap", "filter", "entry", "sonda path"],
                    &[KeyCode::Backspace],
                    "no text names the key that deletes a letter",
                ),
                (
                    &["sonda path"],
                    &[KeyCode::Enter, KeyCode::Esc],
                    "the prompt for a path names no key",
                ),
                (
                    &["flap"],
                    &[KeyCode::Up, KeyCode::Down],
                    "the form names Tab for the next field",
                ),
            ],
            &[
                (
                    &["filter", "entry"],
                    &[KeyCode::Left, KeyCode::Right],
                    "only Enter and Esc of their keys end a text",
                ),
                (
                    &["filter", "entry", "flap"],
                    &[KeyCode::Char('h'), KeyCode::Char('l')],
                    "a letter is typed",
                ),
                (
                    &["menu"],
                    &[KeyCode::Right, KeyCode::Char('l')],
                    "only Enter runs an action",
                ),
            ],
        );
    }

    #[test]
    fn every_key_is_in_the_full_help_of_its_workbench() {
        const WORKBENCHES: [&str; 5] = ["Chooser", "Devices", "Services", "Lab", "Observability"];
        let mut shown: Vec<String> = Vec::new();
        let mut helped: Vec<String> = Vec::new();
        for state in guarded_states() {
            let model = state.settled();
            let place = Place::of(&model);
            let workbench = if place == Place::Chooser {
                format!("{place:?}")
            } else {
                format!("{:?}", model.workbench())
            };
            let keys: Vec<String> = match mode_of(&model) {
                Some(held) => held.keys.into_iter().map(|(key, _)| key).collect(),
                None => rows(place, &model, true)
                    .iter()
                    .map(|row| match row.source {
                        Source::Key(key) if place == Place::Chooser => {
                            key.short.unwrap_or(key.full).to_string()
                        }
                        _ => codes(row).0,
                    })
                    .collect(),
            };
            let help = full_help(&model, DIGITS.full.to_string());
            shown.extend(keys.iter().map(|key| format!("{workbench} {key:?}")));
            helped.extend(help.iter().map(|(key, _)| format!("{workbench} {key:?}")));
        }
        shown.retain(|key| !helped.contains(key));
        let exceptions: [Exception<&str>; 9] = [
            (
                &WORKBENCHES,
                &["PgUp PgDn"],
                "a note under the full help names it",
            ),
            (&WORKBENCHES, &["a"], "the bottom line names it"),
            (
                &["Devices", "Services"],
                &["Ctrl-]", "c"],
                "the bottom line of a session names it",
            ),
            (&["Devices"], &["←/→"], "the flap form names it"),
            (
                &["Devices", "Services"],
                &["y"],
                "the question itself names it",
            ),
            (&["Services"], &["n"], "the note of the Sonda tab names it"),
            (&["Lab"], &["Enter"], "the short help names it"),
            (&["Lab"], &["f"], "the note of the run pane names it"),
            (
                &["Observability"],
                &["- +"],
                "the bottom line of each view names it",
            ),
        ];
        assert_eq!(
            in_order(shown),
            excepted(&exceptions, &WORKBENCHES.map(String::from)),
            "keys that are not in the full help, and the exceptions"
        );
    }

    #[test]
    fn the_notes_of_the_full_help_name_the_keys_with_their_words() {
        let hints = |hints: &[Hint]| -> String {
            hints
                .iter()
                .map(|hint| hint.text())
                .collect::<Vec<_>>()
                .join("  ")
        };
        let (page, words) = own(&PAGE).entry();

        assert_eq!(
            HELP_PAGE,
            format!("{page}  {words} where j and k {}", MOVE.word)
        );
        assert_eq!(
            HELP_RUN,
            format!(
                "run pane, after {}: {}",
                PANE.shown,
                hints(&[SCROLLS, own(&PAUSE), FOLDS])
            )
        );
        assert_eq!(
            HELP_SONDA,
            format!(
                "sonda tab: {}",
                hints(&[DETAILS, own(&LOAD), own(&DELETE), own(&REFRESH)])
            )
        );
        assert!(HELP_ALERTS.starts_with(&format!("alerts box: {} picks", ENTER.shown)));
        assert!(MOVE
            .codes
            .starts_with(&[KeyCode::Char('j'), KeyCode::Char('k')]));
    }

    #[test]
    fn in_the_device_list_a_key_of_the_shown_tab_says_to_press_enter_first() {
        let environment: fn() -> Model = || devices_model(environment_located("infrahub"));
        let after = |build: fn() -> Model, keys: &[KeyCode]| {
            let mut model = build();
            for pressed in keys {
                code(&mut model, *pressed);
            }
            model
        };
        let keys_of = |tab| match tab {
            Tab::Overview | Tab::Timeline => "[]-+",
            Tab::Interfaces => "[]",
            Tab::Logs => "[]f",
            Tab::Config => "[]nNv",
            other => panic!("{other:?}"),
        };
        for build in [environment, lab_devices_model] {
            let tabs = build().device_tabs();
            let in_list = tabs.iter().filter(|tab| **tab != Tab::Terminal);
            for (turns, tab) in in_list.enumerate() {
                let shown = || after(build, &vec![KeyCode::Tab; turns]);
                assert_eq!((shown().focus(), shown().tab()), (Focus::List, *tab));
                let mut entered = String::new();
                for pressed in every_key() {
                    let answer = answer_to(&mut shown(), KeyEvent::from(pressed));
                    if !matches!(answer, Answer::Idle) {
                        continue;
                    }
                    let mut model = shown();
                    code(&mut model, pressed);
                    let notice = model.notice().unwrap();
                    if let KeyCode::Char(typed) = pressed {
                        if notice == format!("to use {typed} in this tab, press Enter first") {
                            entered.push(typed);
                            continue;
                        }
                    }
                    assert!(!notice.contains("Enter"), "{tab:?} {pressed:?}: {notice}");
                    if let Some(Idle::Text(text)) = key(pressed).map(|key| key.idle) {
                        assert_eq!(notice, text, "{tab:?} {pressed:?}");
                    }
                }
                assert_eq!(entered, keys_of(*tab), "{tab:?}");
            }
        }

        let alert_row = [KeyCode::Char('j'); 2];
        let menu = [KeyCode::Char('a')];
        let chooser = [KeyCode::Char('e')];
        let help = [KeyCode::Char('?')];
        for keys in [&alert_row[..], &menu, &chooser, &help] {
            let mut model = after(environment, keys);
            code(&mut model, KeyCode::Char('-'));
            let text = "- + change the time window of the timeline and the graphs";
            assert_eq!(model.notice(), Some(text), "{keys:?}");
        }
    }

    #[test]
    fn a_number_in_the_chooser_says_to_choose_an_environment_first() {
        let first: fn() -> Model = || chooser(&["nobs-t-packt"]);
        let reopened: fn() -> Model = || {
            let mut model = lab_devices_model();
            code(&mut model, KeyCode::Char('e'));
            model
        };
        for (state, build, is_reopened) in [("first", first, false), ("reopened", reopened, true)] {
            for layer in [None, Some('?'), Some('a')] {
                let mut model = build();
                if let Some(opens) = layer {
                    code(&mut model, KeyCode::Char(opens));
                }
                for number in '1'..='9' {
                    code(&mut model, KeyCode::Char(number));

                    assert_eq!(
                        model.notice(),
                        Some("choose an environment first; a number opens a workbench"),
                        "{state} {layer:?} {number}"
                    );
                    assert!(model.chooser(), "{state} {layer:?} {number}");
                    assert_eq!(model.chooser_reopened(), is_reopened, "{state}");
                    assert_eq!(model.help(), layer == Some('?'), "{state} {number}");
                    assert_eq!(
                        model.menu().is_some(),
                        layer == Some('a'),
                        "{state} {number}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_key_that_cannot_work_gives_the_text_of_its_key() {
        let first_chooser: fn() -> Model = || chooser(&["nobs-t-packt"]);
        let empty_chooser: fn() -> Model = || chooser(&[]);
        let devices: fn() -> Model = lab_devices_model;
        let run_pane: fn() -> Model = || {
            let mut model = lab_devices_model();
            code(&mut model, KeyCode::Char('o'));
            model
        };
        let sonda: fn() -> Model = sonda_tab;
        let chooser_over_sonda: fn() -> Model = || {
            let mut model = sonda_tab();
            code(&mut model, KeyCode::Char('e'));
            model
        };
        let end = "already at the end of this list or text";
        let open = "nothing to open here";
        let top = "already at the top";
        let tab = "Tab and Shift-Tab change the tab where there are tabs";
        let filter = "/ filters the devices, the alerts or a log";
        let pause = "f pauses or follows a log or the run pane";
        let difference = "n N find differences in the Config tab; n loads in Sonda";
        let view = "v switches the view of the Config tab";
        let error = "x closes the red error line when one shows";
        let close = "c closes a terminal session in the terminal tab";
        let yes = "y answers a question";
        let delete = "d deletes the selected scenario; none is selected";
        let cases = [
            ("chooser", first_chooser, KeyCode::Char('j'), end),
            ("chooser", first_chooser, KeyCode::Char('k'), end),
            ("chooser", first_chooser, KeyCode::Up, end),
            ("chooser", first_chooser, KeyCode::Down, end),
            ("chooser", first_chooser, KeyCode::PageUp, end),
            ("chooser", first_chooser, KeyCode::PageDown, end),
            ("empty chooser", empty_chooser, KeyCode::Right, open),
            ("empty chooser", empty_chooser, KeyCode::Char('l'), open),
            ("empty chooser", empty_chooser, KeyCode::Enter, open),
            ("chooser", first_chooser, KeyCode::Left, top),
            ("chooser", first_chooser, KeyCode::Char('h'), top),
            ("chooser", first_chooser, KeyCode::Esc, top),
            ("chooser", first_chooser, KeyCode::Tab, tab),
            ("chooser", first_chooser, KeyCode::BackTab, tab),
            (
                "devices",
                devices,
                KeyCode::Char('['),
                "to use [ in this tab, press Enter first",
            ),
            (
                "devices",
                devices,
                KeyCode::Char(']'),
                "to use ] in this tab, press Enter first",
            ),
            ("chooser", first_chooser, KeyCode::Char('/'), filter),
            ("devices", devices, KeyCode::Char('f'), pause),
            ("devices", devices, KeyCode::Char('n'), difference),
            ("devices", devices, KeyCode::Char('N'), difference),
            ("devices", devices, KeyCode::Char('v'), view),
            (
                "devices",
                devices,
                KeyCode::Char('-'),
                "to use - in this tab, press Enter first",
            ),
            (
                "devices",
                devices,
                KeyCode::Char('+'),
                "to use + in this tab, press Enter first",
            ),
            ("devices", devices, KeyCode::Char('x'), error),
            ("chooser", first_chooser, KeyCode::Char('x'), error),
            ("devices", devices, KeyCode::Char('c'), close),
            ("devices", devices, KeyCode::Char('y'), yes),
            ("sonda", sonda, KeyCode::Char('d'), delete),
            (
                "chooser over sonda",
                chooser_over_sonda,
                KeyCode::Char('d'),
                "d works on an environment",
            ),
            (
                "chooser",
                first_chooser,
                KeyCode::Char('d'),
                "d works on an environment",
            ),
            (
                "sonda",
                sonda,
                KeyCode::Char('2'),
                "2 opens this workbench; it is open",
            ),
            (
                "devices",
                devices,
                KeyCode::Char('9'),
                "the workbenches are 1 to 4",
            ),
            (
                "chooser",
                first_chooser,
                KeyCode::Char('2'),
                "choose an environment first; a number opens a workbench",
            ),
            (
                "chooser",
                first_chooser,
                KeyCode::Char('e'),
                "e does nothing here",
            ),
            (
                "chooser",
                first_chooser,
                KeyCode::Char('t'),
                "t works on a service row",
            ),
            (
                "chooser",
                first_chooser,
                KeyCode::Char('r'),
                "r does nothing here",
            ),
            (
                "chooser",
                first_chooser,
                KeyCode::Char('o'),
                "o does nothing here",
            ),
            (
                "run pane",
                run_pane,
                KeyCode::Char(' '),
                "  does nothing here",
            ),
            (
                "chooser",
                first_chooser,
                KeyCode::Char('m'),
                "m works on a device",
            ),
        ];
        for (state, model, pressed, text) in cases {
            let mut model = model();

            code(&mut model, pressed);

            assert_eq!(model.notice(), Some(text), "{state}: {pressed:?}");
        }
    }
}
