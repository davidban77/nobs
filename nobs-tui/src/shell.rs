use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::vec::Drain;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use nobs_core::alertmanager::{Alert, Silence};
use nobs_core::cascade;
use nobs_core::check;
use nobs_core::containerlab::sudo_refused_line;
use nobs_core::count::counted;
use nobs_core::device::{self, Password, Syntax};
use nobs_core::env::{read_env, EnvPairs};
use nobs_core::environment::{Backend, Environment, Host};
use nobs_core::intended::{self, compare, missing, Checked, Failure};
use nobs_core::lab;
use nobs_core::locate::{locate, Found, Kind, Located, Nodes, FILE};
use nobs_core::loki::Line;
use nobs_core::names::{self, Names};
use nobs_core::prefect::FlowRun;
use nobs_core::project::Rendered;
use nobs_core::prometheus::Sample;
use nobs_core::sonda::Sonda;
use nobs_core::sot::{Device, Session, SourceOfTruth};
use nobs_core::status::{self, Urls, SERVICES};
use nobs_core::time;

use nobs_core::actions::{self as core_actions, On, Verdict};

use crate::actions::{
    allowed, fits, flat, need_text, pair, pieces, question, simulated, verdict, Action, Allowed,
    Ask, HandsBack, Row, Target, ACTIONS, EXEC, FLAP_SIMULATED, SAVE, SCENARIO, YES,
};
use crate::book;
use crate::data::{self, Prompt};
use crate::devices;
use crate::history::{since_1970, History, Key, Points, Series};
use crate::keymap::{self, Answer, Place};
use crate::run::{self, End};
use crate::terminal::{self, Closed, Sessions, SHELL};
use crate::theme::{Depth, Theme};

pub(crate) const LOG_LINES: usize = 2000;
pub const WINDOW_MINUTES: u64 = 30;
const WINDOW_MIN: u64 = 1;
const WINDOW_MAX: u64 = 1440;
const FOLD_AFTER: Duration = Duration::from_secs(5);
const SIMULATOR_TABS: [Tab; 3] = [Tab::Overview, Tab::Logs, Tab::Sonda];
const CONTAINER_TABS: [Tab; 2] = [Tab::Overview, Tab::Logs];
const SIMULATOR_SHELL_TABS: [Tab; 4] = [Tab::Overview, Tab::Logs, Tab::Terminal, Tab::Sonda];
const CONTAINER_SHELL_TABS: [Tab; 3] = [Tab::Overview, Tab::Logs, Tab::Terminal];
const SONDA_ONLY_TABS: [Tab; 2] = [Tab::Overview, Tab::Sonda];
const EXTERNAL_TABS: [Tab; 1] = [Tab::Overview];
pub(crate) const DEVICE_TABS: [Tab; 4] = [Tab::Overview, Tab::Interfaces, Tab::Timeline, Tab::Logs];
const LAB_DEVICE_TABS: [Tab; 6] = [
    Tab::Overview,
    Tab::Interfaces,
    Tab::Config,
    Tab::Timeline,
    Tab::Logs,
    Tab::Terminal,
];
pub(crate) const OBSERVABILITY_TABS: [Tab; 3] = [Tab::Alerts, Tab::Logs, Tab::Metrics];
const MIN_SIZE: (u16, u16) = (60, 15);
pub(crate) const RUNNING: &str = "running";
pub(crate) const EXTERNAL: &str = "external";
pub(crate) const DOCKER_LOGS: &str = "docker logs";

pub type ShownDeviceLogs<'a> = (&'a str, Vec<(i64, &'a str)>, bool, usize);
pub type ShownLabLogs<'a> = (
    Vec<(i64, &'a str, &'a str)>,
    bool,
    Option<usize>,
    Option<usize>,
);
pub(crate) type Lookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
type Labels = BTreeMap<String, String>;

#[derive(Clone)]
pub struct Start {
    pub lab: Option<Located>,
    pub nodes: Option<Nodes>,
    pub topology: Option<PathBuf>,
    pub stacks: Vec<Stack>,
    pub sonda: SondaTarget,
    pub home: Workbench,
    pub chooser: bool,
    pub source: Option<Arc<dyn SourceOfTruth>>,
    pub source_error: Option<String>,
    pub source_service: Option<status::Service>,
    pub backend: Option<Backend>,
    pub urls: Urls,
    pub program: PathBuf,
    pub login: Lookup,
}

impl fmt::Debug for Start {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Start")
            .field("lab", &self.lab)
            .field("nodes", &self.nodes)
            .field("topology", &self.topology)
            .field("stacks", &self.stacks)
            .field("sonda", &self.sonda)
            .field("home", &self.home)
            .field("chooser", &self.chooser)
            .field("source", &self.source.as_ref().map(|_| ".."))
            .field("source_error", &self.source_error)
            .field("source_service", &self.source_service)
            .field("backend", &self.backend)
            .field("urls", &self.urls)
            .field("program", &self.program)
            .field("login", &"..")
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Login {
    pub user: Option<String>,
    pub password: Option<Password>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SondaTarget {
    pub server: Option<String>,
    pub api_key: Option<String>,
}

impl fmt::Debug for SondaTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SondaTarget")
            .field("server", &self.server)
            .field("api_key", &self.api_key.as_ref().map(|_| ".."))
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Workbench {
    Devices,
    Services,
    Lab,
    Observability,
}

pub(crate) const WORKBENCHES: [Workbench; 4] = [
    Workbench::Devices,
    Workbench::Services,
    Workbench::Lab,
    Workbench::Observability,
];

impl Workbench {
    pub fn title(self, wide: bool) -> &'static str {
        match self {
            Workbench::Devices => "devices",
            Workbench::Services => "services",
            Workbench::Lab => "lab",
            Workbench::Observability if wide => "observability",
            Workbench::Observability => "obs",
        }
    }
}

pub(crate) fn workbench_place(code: KeyCode) -> Option<usize> {
    let KeyCode::Char(typed) = code else {
        return None;
    };
    let place = usize::try_from(typed.to_digit(10)?).ok()?.checked_sub(1)?;
    (place < WORKBENCHES.len()).then_some(place)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    List,
    Tabs,
    Lines,
    Run,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Interfaces,
    Config,
    Timeline,
    Logs,
    Sonda,
    Alerts,
    Metrics,
    Terminal,
}

impl Tab {
    pub fn title(self, wide: bool) -> &'static str {
        match self {
            Tab::Overview => "overview",
            Tab::Interfaces if wide => "interfaces",
            Tab::Interfaces => "ifaces",
            Tab::Config => "config",
            Tab::Timeline => "timeline",
            Tab::Logs => "logs",
            Tab::Sonda => "scenarios",
            Tab::Alerts => "alerts",
            Tab::Metrics => "metrics",
            Tab::Terminal => "terminal",
        }
    }
}

fn step<T: Copy + PartialEq>(tabs: &[T], tab: T, forward: bool) -> T {
    let at = tabs
        .iter()
        .position(|candidate| *candidate == tab)
        .unwrap_or(0);
    let next = if forward {
        (at + 1) % tabs.len()
    } else {
        (at + tabs.len() - 1) % tabs.len()
    };
    tabs[next]
}

fn kept_row<T>(shown: &[T], kept: impl Fn(&T) -> bool) -> Option<usize> {
    shown
        .iter()
        .position(kept)
        .or((!shown.is_empty()).then_some(0))
}

fn neighbour<T: Copy>(shown: &[T], row: usize, down: bool) -> Option<T> {
    let next = if down {
        Some(row + 1)
    } else {
        row.checked_sub(1)
    };
    shown.get(next?).copied()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    Device(usize),
    Alert(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackKind {
    Environment,
    BookLab,
    Lab,
    Sonda,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stack {
    pub name: String,
    pub kind: StackKind,
    pub path: PathBuf,
    pub compose: PathBuf,
    pub project: Option<String>,
    pub env: EnvPairs,
    pub shows_sonda: bool,
    pub environment: Option<Environment>,
    pub refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StackState {
    Unknown,
    Up { running: usize, total: usize },
    Down { total: usize },
    Failed,
    Refused,
}

impl StackState {
    pub fn text(&self) -> String {
        match self {
            StackState::Unknown | StackState::Failed => "?".to_string(),
            StackState::Up { running, total } => format!("up {running}/{total}"),
            StackState::Down { total } => format!("down 0/{total}"),
            StackState::Refused => "refused".to_string(),
        }
    }

    pub fn total(&self) -> Option<usize> {
        match self {
            StackState::Up { total, .. } | StackState::Down { total } => Some(*total),
            StackState::Unknown | StackState::Failed | StackState::Refused => None,
        }
    }

    fn of(defined: &[String], listed: &[lab::Service]) -> StackState {
        let total = defined.len();
        let running = defined
            .iter()
            .filter(|name| {
                listed
                    .iter()
                    .any(|row| row.name == **name && row.state == RUNNING)
            })
            .count();
        if running > 0 {
            StackState::Up { running, total }
        } else {
            StackState::Down { total }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Unknown,
    NotInLab,
    StackDown,
    Answers,
    NoAnswer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Need {
    Service(status::Service),
    AnyOf(&'static [Need]),
    ComposeServices,
    NoComposeServices,
    EnvironmentStack,
    InfrahubSource,
    Devices,
    LabNodes,
    SimulatedDevices,
    Nodes(&'static [Nodes]),
    Chapters,
}

pub(crate) fn absent(reach: Reach, word: &str) -> Option<String> {
    match reach {
        Reach::NotInLab => Some(format!("no {word} in this environment")),
        Reach::StackDown => Some("the environment is down".to_string()),
        Reach::Unknown | Reach::Answers | Reach::NoAnswer => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub state: String,
    pub health: Option<String>,
    pub port: Option<String>,
    pub age: Option<String>,
    pub container_health: Option<String>,
    pub exit_code: Option<i32>,
    pub image: Option<String>,
    pub status: Option<String>,
    pub publishers: Vec<lab::Publisher>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub service: String,
    pub state: String,
}

#[derive(Debug)]
pub enum Update {
    Services(
        usize,
        Result<Vec<String>, String>,
        Result<Vec<lab::Service>, String>,
    ),
    Health(usize, Vec<Health>),
    Logs(usize, String, Result<Vec<String>, String>),
    Sonda(data::Update),
    Note(data::Note),
    Stopped(String),
    Devices(Result<Vec<Device>, String>),
    Metrics(Result<Vec<Sample>, String>),
    Alerts(Result<Vec<Alert>, String>),
    Silences(Result<Vec<Silence>, String>),
    Version(status::Service, String),
    Depends(usize, Result<BTreeMap<String, Vec<String>>, String>),
    History(Result<Vec<(Key, Points)>, String>),
    DeviceLogs(String, Result<Vec<Line>, String>),
    Rcas(String, Result<Vec<Line>, String>),
    LabLogs(Result<Vec<(Labels, Line)>, String>),
    FlowRuns(Result<Vec<FlowRun>, String>),
    ActionLine(String),
    ActionError(String),
    ActionEnded(run::End),
    Nodes(Result<Vec<book::NodeRow>, String>),
    Files(Rendered),
    Intended(Vec<(String, Result<String, Failure>, Option<Syntax>)>),
    Checked(Vec<(String, Result<Vec<String>, String>)>),
    TermOutput(u64, Vec<u8>),
    TermEnded(u64, i32),
    Asked(Result<bool, String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Quit,
    Refresh,
    SelectStack(usize),
    Depends(usize),
    OpenLogs {
        stack: usize,
        service: String,
    },
    Follow(bool),
    FollowDevice(bool),
    FollowLab(bool),
    CloseLogs,
    Sonda(data::Command),
    SelectDevice(String),
    OpenTab(Tab),
    Window(u64),
    Run {
        program: PathBuf,
        args: Vec<OsString>,
        login: Login,
        allowed: Allowed,
    },
    Stop,
    Ask(status::Service, bool),
    TermOpen {
        id: u64,
        program: PathBuf,
        args: Vec<OsString>,
        dir: PathBuf,
        size: (u16, u16),
        login: Login,
        allowed: Allowed,
    },
    TermWrite {
        id: u64,
        bytes: Vec<u8>,
    },
    TermResize {
        id: u64,
        size: (u16, u16),
    },
    TermClose(u64),
    AskSudo(Vec<String>),
    Collect(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    Running,
    Stopping,
    Ended(End),
    NotRun,
}

#[derive(Debug)]
pub struct Run {
    pub words: String,
    pub command: String,
    pub target: Target,
    pub lines: Vec<String>,
    pub output: Option<Vec<String>>,
    pub(crate) hands_back: HandsBack,
    pub started: Instant,
    pub ended: Option<Instant>,
    pub state: RunState,
    pub(crate) typed: bool,
    pub(crate) asked: bool,
}

struct RunView {
    scroll: usize,
    following: bool,
    overflow: usize,
    drawn: bool,
    cut: Vec<String>,
    rows: RefCell<Option<(usize, Rc<[ratatui::text::Line<'static>]>)>>,
}

impl Default for RunView {
    fn default() -> RunView {
        RunView {
            scroll: 0,
            following: true,
            overflow: 0,
            drawn: false,
            cut: Vec::new(),
            rows: RefCell::default(),
        }
    }
}

pub(crate) struct RunMeasure {
    pub overflow: usize,
    pub cut_rows: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub lines: Vec<String>,
    pub fetched: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intended {
    pub text: Result<String, Failure>,
    pub since: String,
    pub syntax: Option<Syntax>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntendedView<'a> {
    pub since: &'a str,
    pub lines: usize,
    pub fetched: Option<&'a str>,
    pub missing: Option<usize>,
    pub rows: Vec<(char, &'a str)>,
    pub scroll: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agreement {
    Unknown,
    Failed,
    InSync,
    Missing(usize),
}

pub fn check_folder() -> PathBuf {
    std::env::temp_dir().join(format!("nobs-check-{}", std::process::id()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfigView {
    Intended,
    Running,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    Pending {
        args: Vec<Vec<OsString>>,
        target: Target,
        text: String,
        command: String,
        login: Option<Login>,
        hands_back: HandsBack,
        allowed: Allowed,
    },
    Quit {
        sessions: Vec<String>,
        action: bool,
    },
    Open {
        index: usize,
        name: String,
        sessions: Vec<String>,
        action: bool,
    },
}

impl Question {
    pub fn text(&self) -> String {
        match self {
            Question::Pending { text, .. } => text.clone(),
            Question::Quit { sessions, action } => leaving(sessions, *action, "quit"),
            Question::Open {
                name,
                sessions,
                action,
                ..
            } => leaving(sessions, *action, &format!("open {name}")),
        }
    }

    pub fn command(&self) -> Option<&str> {
        match self {
            Question::Pending { command, .. } => Some(command),
            Question::Quit { .. } | Question::Open { .. } => None,
        }
    }
}

fn leaving(sessions: &[String], action: bool, then: &str) -> String {
    if sessions.is_empty() {
        return format!("an action is running: stop it and {then}? y/n");
    }
    let open = match sessions.len() {
        1 => "1 terminal session is open".to_string(),
        count => format!("{count} terminal sessions are open"),
    };
    let names = sessions.join(", ");
    if action {
        format!("an action is running and {open}: {names}\nstop it, close them and {then}? y/n")
    } else {
        format!("{open}: {names}\n{then} and close them? y/n")
    }
}

#[derive(Clone, Copy)]
enum Pick {
    Ready(usize),
    AfterTheStop(usize),
}

fn shown_command(args: &[Vec<OsString>]) -> String {
    let name = args
        .first()
        .and_then(|pair| pair.get(1))
        .and_then(|dir| Path::new(dir).file_name())
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let shown: Vec<Vec<OsString>> = [vec![OsString::from("nobs")], pair("--environment", name)]
        .into_iter()
        .chain(
            args.iter()
                .skip(1)
                .filter(|piece| piece.first().is_none_or(|flag| flag != SAVE))
                .cloned(),
        )
        .collect();
    joined(&shown)
}

pub fn not_stopped(group: u32) -> String {
    format!(
        "the action did not stop: a program it started is still running in process group {group}"
    )
}

fn fetch_failure(device: &str, lines: &[String], code: i32) -> String {
    let start = device::error_line(device, &device::Error::Library(String::new()));
    lines.last().map_or_else(
        || format!("exit {code}"),
        |line| {
            line.strip_prefix(&start)
                .map_or_else(|| check::exit_words(code), str::to_string)
        },
    )
}

pub(crate) const NO_BREAK: char = '\u{a0}';

fn joined(pieces: &[Vec<OsString>]) -> String {
    pieces
        .iter()
        .map(|piece| {
            piece
                .iter()
                .map(|arg| arg.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
                .replace(' ', &NO_BREAK.to_string())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn words(pieces: &[Vec<OsString>]) -> String {
    let said: Vec<Vec<OsString>> = pieces
        .iter()
        .skip(1)
        .filter(|piece| piece.first().is_none_or(|flag| flag != SAVE && flag != YES))
        .cloned()
        .collect();
    joined(&said)
}

#[derive(Default)]
struct TypedText {
    text: Option<String>,
    typing: bool,
}

impl TypedText {
    fn start(&mut self) -> Answer {
        self.text.get_or_insert_with(String::new);
        moved(true, &mut self.typing)
    }

    fn type_key(&mut self, code: KeyCode) -> Answer {
        match code {
            KeyCode::Esc => *self = TypedText::default(),
            KeyCode::Enter => {
                self.typing = false;
                if self.text.as_deref() == Some("") {
                    self.text = None;
                }
            }
            KeyCode::Backspace => {
                return Answer::changed(self.text.as_mut().and_then(String::pop).is_some());
            }
            KeyCode::Char(typed) => self.text.get_or_insert_with(String::new).push(typed),
            _ => return Answer::Idle,
        }
        Answer::Did(Vec::new())
    }

    fn set(&self) -> Option<&str> {
        self.text.as_deref().filter(|text| !text.is_empty())
    }

    fn matches(&self, text: &str) -> bool {
        self.text
            .as_deref()
            .is_none_or(|filter| text.contains(filter))
    }

    fn matches_any_case(&self, text: &str) -> bool {
        self.text
            .as_deref()
            .is_none_or(|filter| text.to_lowercase().contains(&filter.to_lowercase()))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum MarkedBox {
    DeviceList,
    View,
}

#[derive(Default)]
pub(crate) struct SetMark {
    pub(crate) filter: Option<String>,
    pub(crate) count: Option<String>,
    pub(crate) window: Option<String>,
}

pub(crate) struct FlapForm {
    device: String,
    interfaces: Vec<String>,
    chosen: usize,
    down: String,
    times: String,
    field: usize,
    login: Login,
}

fn simulated_flap() -> (u64, u32) {
    let [total, up, down] = [cascade::FLAP_DURATION, cascade::FLAP_UP, cascade::FLAP_DOWN]
        .map(|duration| cascade::seconds(duration).unwrap_or(0.0));
    (down as u64, (total / (up + down)) as u32)
}

impl FlapForm {
    pub(crate) fn interface(&self) -> &str {
        self.interfaces.get(self.chosen).map_or("", String::as_str)
    }

    pub(crate) fn fields(&self) -> [(&str, bool); 3] {
        [
            (self.interface(), self.field == 0),
            (&self.down, self.field == 1),
            (&self.times, self.field == 2),
        ]
    }

    pub(crate) fn device(&self) -> &str {
        &self.device
    }

    pub(crate) fn picks(&self) -> bool {
        self.interfaces.len() > 1
    }

    fn effect(down: u64, times: u32) -> String {
        format!(
            "down for {}, {}",
            counted(down, "second"),
            counted(times, "time")
        )
    }
}

#[derive(PartialEq, Eq)]
enum Step {
    User { then_password: bool },
    Password { user: String },
    Command,
}

#[derive(Clone, Copy)]
enum Then {
    Act(&'static Action),
    Terminal(Allowed),
    Run(HandsBack, Allowed),
}

impl Then {
    fn login(self) -> bool {
        match self {
            Then::Act(action) => action.login && matches!(action.ask, Ask::No | Ask::Text),
            Then::Terminal(_) => SHELL.login,
            Then::Run(..) => true,
        }
    }
}

struct Asked {
    args: Vec<Vec<OsString>>,
    target: Target,
    text: TypedText,
    step: Step,
    then: Then,
    typed: Login,
}

pub(crate) enum LoginEntry<'a> {
    User {
        text: &'a str,
        next: bool,
    },
    Password {
        user: &'a str,
        dots: usize,
        next: bool,
    },
}

struct DeviceLine {
    device: String,
    line: Line,
    shown: String,
}

fn plain(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(next) = chars.next() {
        if next != '\x1b' {
            kept.push(next);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                chars.find(|c| ('\x40'..='\x7e').contains(c));
            }
            Some(']') => {
                chars.next();
                while let Some(inside) = chars.next() {
                    if inside == '\x07' {
                        break;
                    }
                    if inside == '\x1b' {
                        chars.next_if_eq(&'\\');
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    kept
}

struct LogStream {
    lines: Vec<DeviceLine>,
    following: bool,
    filter: TypedText,
}

impl Default for LogStream {
    fn default() -> LogStream {
        LogStream {
            lines: Vec::new(),
            following: true,
            filter: TypedText::default(),
        }
    }
}

impl LogStream {
    fn take(&mut self, lines: Vec<(String, Line)>) {
        for (device, line) in lines {
            if !self
                .lines
                .iter()
                .any(|held| held.device == device && held.line == line)
            {
                let shown = plain(&line.message().unwrap_or_else(|| line.text.clone()));
                self.lines.push(DeviceLine {
                    device,
                    line,
                    shown,
                });
            }
        }
        self.lines
            .sort_by_key(|held| Reverse(held.line.nanoseconds));
        self.lines.truncate(LOG_LINES);
    }

    fn shown(&self) -> Vec<&DeviceLine> {
        self.lines
            .iter()
            .filter(|held| self.filter.matches(&held.shown))
            .collect()
    }

    fn toggle(&mut self) -> bool {
        self.following = !self.following;
        self.following
    }

    fn clear(&mut self) {
        self.lines.clear();
    }
}

struct LogsState {
    service: String,
    lines: Vec<String>,
    following: bool,
    filter: TypedText,
    scroll: usize,
}

impl LogsState {
    fn shown(&self) -> usize {
        self.lines
            .iter()
            .filter(|line| self.filter.matches(stamped(line).1))
            .count()
    }
}

pub struct Model {
    lab: Option<Located>,
    environment: Option<Environment>,
    nodes_from: Option<Nodes>,
    topology: Option<PathBuf>,
    files: Option<Rendered>,
    stacks: Vec<Stack>,
    states: Vec<StackState>,
    defined: Vec<Option<Vec<String>>>,
    urls: Urls,
    asks: Vec<status::Service>,
    selected: usize,
    workbench: Workbench,
    focus: Focus,
    tab: Tab,
    chooser: bool,
    chooser_row: Option<usize>,
    pick: Option<Pick>,
    services: Vec<Service>,
    health: Vec<Health>,
    service: usize,
    logs: Option<LogsState>,
    server: Option<String>,
    sonda: data::Model,
    errors: Vec<(Option<usize>, String, String, Instant)>,
    help: bool,
    help_scroll: usize,
    help_all: bool,
    menu: Option<usize>,
    help_overflow: usize,
    run_pane: bool,
    size: (u16, u16),
    shown: usize,
    now: Instant,
    wall: SystemTime,
    clock: String,
    quit: bool,
    exit_code: i32,
    source: bool,
    source_error: Option<String>,
    source_service: Option<status::Service>,
    backend: Option<Backend>,
    devices: Vec<Device>,
    devices_at: Option<Instant>,
    device: usize,
    cursor: Cursor,
    device_filter: TypedText,
    metrics: Option<Vec<Sample>>,
    found: Vec<names::Kind>,
    alerts: Vec<Alert>,
    alerts_ok: bool,
    silences: Vec<Silence>,
    history: History,
    kept_alert: Option<BTreeMap<String, String>>,
    alert_filter: TypedText,
    kept_device: Option<String>,
    metrics_filter: TypedText,
    runs: Vec<FlowRun>,
    rcas: Vec<Line>,
    device_logs: LogStream,
    logs_scroll: usize,
    lab_logs: LogStream,
    lab_mark: Option<(String, Line)>,
    lab_asked: bool,
    view: Tab,
    config_scroll: usize,
    config_filter: TypedText,
    config_view: ConfigView,
    intended: BTreeMap<String, Intended>,
    window: u64,
    timeline_row: usize,
    popup: Option<(String, devices::Entry)>,
    popup_scroll: usize,
    popup_overflow: usize,
    overview_scroll: usize,
    overview_overflow: usize,
    lab_scroll: usize,
    lab_overflow: usize,
    program: PathBuf,
    run: Option<Run>,
    run_view: RunView,
    question: Option<Question>,
    asked: Option<Asked>,
    flap: Option<FlapForm>,
    notice: Option<String>,
    untested: Vec<String>,
    versions: Vec<(status::Service, String)>,
    links: bool,
    depends: Option<BTreeMap<String, Vec<String>>>,
    depends_asked: bool,
    failed: Vec<Target>,
    configs: BTreeMap<String, Config>,
    fetch_errors: BTreeMap<String, String>,
    chapter: usize,
    nodes: Vec<book::NodeRow>,
    nodes_ok: bool,
    node_row: usize,
    interface_row: usize,
    quitting: bool,
    login: Login,
    lookup: Lookup,
    sessions: Sessions,
    kept_tab: Tab,
    title_row: bool,
    theme: Theme,
}

impl Model {
    pub fn new(start: Start) -> Model {
        let Start {
            lab,
            nodes,
            topology,
            stacks,
            sonda,
            home,
            chooser,
            source,
            source_error,
            source_service,
            backend,
            urls,
            program,
            login,
        } = start;
        let sonda_only_start = lab.is_none() && !chooser;
        let selected = match &lab {
            Some(lab) => stacks
                .iter()
                .position(|stack| stack.path == lab.dir)
                .unwrap_or(stacks.len()),
            None if sonda_only_start => stacks
                .iter()
                .position(|stack| stack.kind == StackKind::Sonda)
                .unwrap_or(0),
            None => 0,
        };
        let url = sonda_url(sonda.server.as_deref(), stacks.get(selected));
        let now = Instant::now();
        let errors = source_error
            .clone()
            .map(|text| {
                let source = error_source(status::Service::Sot).to_string();
                (None, source, text, now)
            })
            .into_iter()
            .collect();
        let mut model = Model {
            nodes_from: nodes,
            topology,
            files: None,
            environment: lab.as_ref().map(Located::environment),
            lab,
            states: stacks
                .iter()
                .map(|stack| match stack.refused {
                    Some(_) => StackState::Refused,
                    None => StackState::Unknown,
                })
                .collect(),
            defined: vec![None; stacks.len()],
            urls,
            asks: Vec::new(),
            stacks,
            selected,
            workbench: home,
            focus: if sonda_only_start {
                Focus::Tabs
            } else {
                Focus::List
            },
            tab: if sonda_only_start {
                Tab::Sonda
            } else {
                Tab::Overview
            },
            chooser,
            chooser_row: None,
            pick: None,
            services: Vec::new(),
            health: Vec::new(),
            service: 0,
            logs: None,
            server: sonda.server,
            sonda: data::Model::new(url),
            errors,
            help: false,
            help_scroll: 0,
            help_all: false,
            menu: None,
            help_overflow: 0,
            run_pane: false,
            size: (80, 24),
            theme: Theme::new(Depth::Ansi16),
            shown: 0,
            now,
            wall: UNIX_EPOCH,
            clock: String::new(),
            quit: false,
            exit_code: 0,
            source: source.is_some(),
            source_error,
            source_service,
            backend,
            devices: Vec::new(),
            devices_at: None,
            device: 0,
            cursor: Cursor::Device(0),
            device_filter: TypedText::default(),
            metrics: None,
            found: Vec::new(),
            alerts: Vec::new(),
            alerts_ok: false,
            silences: Vec::new(),
            history: History::default(),
            kept_alert: None,
            alert_filter: TypedText::default(),
            kept_device: None,
            metrics_filter: TypedText::default(),
            runs: Vec::new(),
            rcas: Vec::new(),
            device_logs: LogStream::default(),
            logs_scroll: 0,
            lab_logs: LogStream::default(),
            lab_mark: None,
            lab_asked: false,
            view: Tab::Alerts,
            config_scroll: 0,
            config_filter: TypedText::default(),
            config_view: ConfigView::Intended,
            intended: BTreeMap::new(),
            window: WINDOW_MINUTES,
            timeline_row: 0,
            popup: None,
            popup_scroll: 0,
            popup_overflow: 0,
            overview_scroll: 0,
            overview_overflow: 0,
            lab_scroll: 0,
            lab_overflow: 0,
            program,
            run: None,
            run_view: RunView::default(),
            question: None,
            asked: None,
            flap: None,
            notice: None,
            untested: Vec::new(),
            versions: Vec::new(),
            links: false,
            depends: None,
            depends_asked: false,
            failed: Vec::new(),
            configs: BTreeMap::new(),
            fetch_errors: BTreeMap::new(),
            chapter: 0,
            nodes: Vec::new(),
            nodes_ok: false,
            node_row: 0,
            interface_row: 0,
            quitting: false,
            login: Login::default(),
            lookup: login,
            sessions: Sessions::new(),
            kept_tab: Tab::Overview,
            title_row: false,
        };
        model.chapter = model.chapters().first().copied().unwrap_or(0);
        if model.focus == Focus::List {
            model.focus = model.first_focus();
        }
        model
    }

    fn first_focus(&self) -> Focus {
        if self.workbench == Workbench::Lab && !self.has_chapters_box() {
            Focus::Tabs
        } else {
            Focus::List
        }
    }

    pub fn tick(&mut self, now: Instant, wall: SystemTime, size: (u16, u16)) {
        self.now = now;
        self.wall = wall;
        self.clock = clock(wall);
        self.size = size;
        let done = self.run.as_ref().is_some_and(|run| {
            run.state == RunState::Ended(End::Exited(0))
                && run
                    .ended
                    .is_some_and(|ended| now.saturating_duration_since(ended) >= FOLD_AFTER)
        });
        if done && self.run_pane && self.focus != Focus::Run {
            self.fold_pane();
        }
    }

    pub(crate) fn set_shown(&mut self, rows: usize) {
        self.shown = rows;
    }

    pub(crate) fn page(&self) -> usize {
        self.shown.saturating_sub(1).max(1)
    }

    pub fn too_small(&self) -> bool {
        self.size.0 < MIN_SIZE.0 || self.size.1 < MIN_SIZE.1
    }

    pub fn apply(&mut self, update: Update) -> Vec<Command> {
        if self
            .answer_of(&update)
            .is_some_and(|service| !self.asking().contains(&service))
        {
            return Vec::new();
        }
        let mut commands = self.take(update);
        commands.extend(self.ask_changes());
        commands.extend(self.keep_service());
        self.keep_entry();
        commands
    }

    pub fn reach(&self, service: status::Service) -> Reach {
        if self.refused(self.selected) {
            return Reach::NotInLab;
        }
        self.reach_in(
            service,
            |index| self.in_open_folder(index),
            |index| index == self.selected,
        )
    }

    fn in_open_folder(&self, index: usize) -> bool {
        self.lab.as_ref().map_or(index == self.selected, |lab| {
            self.stacks[index].path == lab.dir
        })
    }

    fn reach_in(
        &self,
        service: status::Service,
        counted: impl Fn(usize) -> bool,
        sonda_counted: impl Fn(usize) -> bool,
    ) -> Reach {
        let compose = status::row(service).compose;
        let holders: Vec<&StackState> = (0..self.stacks.len())
            .filter(|index| counted(*index))
            .filter(|index| {
                self.defined[*index]
                    .as_ref()
                    .is_some_and(|names| names.iter().any(|name| name == compose))
            })
            .map(|index| &self.states[index])
            .collect();
        let up = holders
            .iter()
            .any(|state| matches!(state, StackState::Up { .. }));
        let unknown = (0..self.stacks.len())
            .filter(|index| counted(*index))
            .any(|index| watched(&self.stacks[index]) && self.defined[index].is_none())
            || holders
                .iter()
                .any(|state| !matches!(state, StackState::Up { .. } | StackState::Down { .. }));
        if !up && unknown {
            return Reach::Unknown;
        }
        if !up && !holders.is_empty() {
            return Reach::StackDown;
        }
        let set = match service {
            status::Service::Sonda => (0..self.stacks.len())
                .filter(|index| sonda_counted(*index))
                .any(|index| sonda_set(self.server.as_deref(), &self.stacks[index])),
            _ => self.urls.is_set(service),
        };
        if !up && !set {
            return Reach::NotInLab;
        }
        let failed = self
            .errors
            .iter()
            .any(|(_, source, ..)| source == error_source(service))
            || (service == status::Service::Sonda && self.sonda.error().is_some());
        if failed {
            Reach::NoAnswer
        } else {
            Reach::Answers
        }
    }

    pub(crate) fn has(&self, needs: &[Need]) -> bool {
        needs.iter().all(|need| self.holds(*need))
    }

    fn holds(&self, need: Need) -> bool {
        let listed = |index: usize| self.lab.is_none() || self.in_open_folder(index);
        let mut rows = (0..self.stacks.len()).filter(|index| listed(*index));
        match need {
            Need::Service(service) => self.reach_in(service, listed, listed) != Reach::NotInLab,
            Need::AnyOf(needs) => needs.iter().any(|need| self.holds(*need)),
            Need::NoComposeServices => !self.holds(Need::ComposeServices),
            Need::ComposeServices => rows
                .any(|index| watched(&self.stacks[index]) && self.states[index].total() != Some(0)),
            Need::EnvironmentStack => rows.any(|index| {
                self.stacks[index].kind == StackKind::Environment && !self.refused(index)
            }),
            Need::InfrahubSource => matches!(
                self.lab.as_ref().map(|lab| &lab.kind),
                Some(Kind::Environment(environment))
                    if matches!(environment.sot.backend, Backend::Infrahub { .. })
            ),
            Need::Devices => self.source || self.source_error.is_some(),
            Need::LabNodes => self.lab_with_nodes(),
            Need::SimulatedDevices => crate::actions::simulated(self),
            Need::Nodes(kinds) => self.nodes_from.is_some_and(|nodes| kinds.contains(&nodes)),
            Need::Chapters => !self.chapters().is_empty(),
        }
    }

    pub(crate) fn asking(&self) -> Vec<status::Service> {
        SERVICES
            .iter()
            .map(|row| row.service)
            .filter(|service| matches!(self.reach(*service), Reach::Answers | Reach::NoAnswer))
            .collect()
    }

    pub(crate) fn ask_changes(&mut self) -> Vec<Command> {
        if self.in_first_chooser() {
            return Vec::new();
        }
        let asking = self.asking();
        let mut commands = Vec::new();
        for row in &SERVICES {
            let on = asking.contains(&row.service);
            if on == self.asks.contains(&row.service) {
                continue;
            }
            if !on {
                self.forget(row.service);
            }
            commands.push(Command::Ask(row.service, on));
        }
        self.asks = asking;
        let lab = self.lab_wanted();
        if lab != self.lab_asked {
            self.lab_asked = lab;
            commands.push(Command::FollowLab(lab));
        }
        self.keep_alert();
        self.keep_marked_device();
        self.keep_mark();
        commands
    }

    fn lab_wanted(&self) -> bool {
        self.workbench == Workbench::Observability
            && self.view == Tab::Logs
            && self.lab_logs.following
    }

    fn answer_of(&self, update: &Update) -> Option<status::Service> {
        match update {
            Update::Metrics(_) => Some(status::Service::Metrics),
            Update::Alerts(_) | Update::Silences(_) => Some(status::Service::Alerts),
            Update::DeviceLogs(..) | Update::Rcas(..) | Update::LabLogs(_) => {
                Some(status::Service::Logs)
            }
            Update::FlowRuns(_) => Some(status::Service::Flows),
            Update::Devices(_) => self.source_service,
            Update::Sonda(_) => Some(status::Service::Sonda),
            _ => None,
        }
    }

    fn forget(&mut self, service: status::Service) {
        let compose = status::row(service).compose;
        self.health.retain(|entry| entry.service != compose);
        self.rate_services();
        match service {
            status::Service::Metrics => self.metrics = None,
            status::Service::Logs => {
                self.device_logs.clear();
                self.lab_logs.clear();
                self.rcas.clear();
            }
            status::Service::Alerts => {
                self.alerts.clear();
                self.silences.clear();
                self.alerts_ok = false;
                if let Cursor::Alert(_) = self.cursor {
                    self.cursor = Cursor::Device(self.device);
                }
            }
            status::Service::Flows => self.runs.clear(),
            status::Service::Sonda => {
                self.sonda = data::Model::new(self.sonda.server().to_string());
            }
            status::Service::Sot if self.source_service == Some(service) => {
                self.devices.clear();
                self.devices_at = None;
                self.device = 0;
                if let Cursor::Device(_) = self.cursor {
                    self.cursor = Cursor::Device(0);
                }
            }
            status::Service::Sot | status::Service::Grafana => return,
        }
        self.clear_error(error_source(service));
    }

    fn rate_services(&mut self) {
        for service in &mut self.services {
            service.health = health_of(&self.health, &service.name, &service.state);
        }
    }

    fn take(&mut self, update: Update) -> Vec<Command> {
        match update {
            Update::Services(index, defined, listed) => self.apply_services(index, defined, listed),
            Update::Health(index, list) => {
                if index != self.selected {
                    return Vec::new();
                }
                self.health = list;
                self.rate_services();
            }
            Update::Logs(index, service, Ok(lines)) => {
                self.clear_error(DOCKER_LOGS);
                if index != self.selected {
                    return Vec::new();
                }
                let Some(logs) = self.logs.as_mut().filter(|logs| logs.service == service) else {
                    return Vec::new();
                };
                logs.lines.extend(lines.iter().map(|line| plain(line)));
                keep_last(&mut logs.lines);
            }
            Update::Logs(_, service, Err(text)) => {
                self.fail(DOCKER_LOGS, format!("{service}: {text}"));
            }
            Update::Sonda(update) => self.sonda.apply(update),
            Update::Note(note) => self.sonda.note(note.text, note.at),
            Update::Version(service, version) => {
                if self.version(service).is_none() {
                    if let Some(sentence) = untested(service, &version) {
                        self.untested.push(sentence);
                    }
                }
                self.versions.retain(|(known, _)| *known != service);
                self.versions.push((service, version));
            }
            Update::Depends(index, needs) => {
                if index == self.selected {
                    self.depends = needs.ok();
                }
            }
            Update::Stopped(source) => {
                let service = SERVICES
                    .iter()
                    .find(|row| row.word == source)
                    .map(|row| row.service);
                match service {
                    Some(status::Service::Metrics) => self.metrics = None,
                    Some(status::Service::Alerts) => self.alerts_ok = false,
                    Some(status::Service::Logs) => {
                        self.device_logs.following = false;
                        self.lab_logs.following = false;
                    }
                    _ if source == "nodes" => self.nodes_ok = false,
                    _ => {}
                }
                self.fail(&source, "polling stopped".to_string());
            }
            Update::Devices(Ok(list)) => {
                self.devices = list;
                self.devices_at = Some(self.now);
                let last = self.devices.len().saturating_sub(1);
                let typed = self
                    .sessions
                    .typed()
                    .and_then(|session| self.device_index(&session.device));
                self.device = typed.unwrap_or(self.device.min(last));
                if let Cursor::Device(at) = self.cursor {
                    self.cursor = Cursor::Device(typed.unwrap_or(at.min(last)));
                }
                self.clear_error(error_source(status::Service::Sot));
                return self.show_cursor();
            }
            Update::Devices(Err(text)) => self.fail(error_source(status::Service::Sot), text),
            Update::Metrics(Ok(samples)) => {
                let devices: Vec<&str> = self
                    .devices
                    .iter()
                    .map(|device| device.name.as_str())
                    .collect();
                self.found = names::found(&self.names(), &samples, Some(&devices));
                self.metrics = Some(samples);
                self.clear_error(error_source(status::Service::Metrics));
            }
            Update::Metrics(Err(text)) => {
                self.metrics = None;
                self.fail(error_source(status::Service::Metrics), text);
            }
            Update::Alerts(Ok(mut list)) => {
                list.sort_by_key(|alert| Reverse(time::parse_rfc3339(&alert.starts_at)));
                self.alerts = list;
                self.alerts_ok = true;
                self.clear_error(error_source(status::Service::Alerts));
                if let Cursor::Alert(at) = self.cursor {
                    let last = self.shown_alerts().len().saturating_sub(1);
                    self.cursor = Cursor::Alert(at.min(last));
                    return self.show_cursor();
                }
            }
            Update::Alerts(Err(text)) => {
                self.alerts_ok = false;
                self.fail(error_source(status::Service::Alerts), text);
                return self.show_cursor();
            }
            Update::Silences(Ok(list)) => {
                let active = list.iter().filter(|silence| silence.state == "active");
                let now = self.wall_seconds();
                self.history.push(
                    Key::Environment(Series::Silences),
                    now,
                    active.count() as f64,
                );
                self.history.trim(now, self.window);
                self.silences = list;
            }
            Update::Silences(Err(_)) => {}
            Update::History(Ok(answers)) => {
                for (key, points) in answers {
                    self.history.fill(key, points);
                }
                self.history.trim(self.wall_seconds(), self.window);
            }
            Update::History(Err(_)) => {}
            Update::DeviceLogs(device, Ok(lines)) => {
                self.clear_error(error_source(status::Service::Logs));
                if !self.is_selected(&device) {
                    return Vec::new();
                }
                self.device_logs.take(
                    lines
                        .into_iter()
                        .map(|line| (device.clone(), line))
                        .collect(),
                );
            }
            Update::DeviceLogs(_, Err(text)) => {
                self.fail(error_source(status::Service::Logs), text);
            }
            Update::Rcas(device, Ok(lines)) => {
                self.clear_error(error_source(status::Service::Logs));
                if self.is_selected(&device) {
                    self.rcas = lines;
                }
            }
            Update::Rcas(_, Err(text)) => self.fail(error_source(status::Service::Logs), text),
            Update::LabLogs(Ok(lines)) => {
                self.clear_error(error_source(status::Service::Logs));
                if self.lab_logs.following {
                    let names = self.names();
                    self.lab_logs.take(
                        lines
                            .into_iter()
                            .filter_map(|(mut labels, line)| {
                                labels.remove(&names.device).map(|device| (device, line))
                            })
                            .collect(),
                    );
                }
            }
            Update::LabLogs(Err(text)) => self.fail(error_source(status::Service::Logs), text),
            Update::FlowRuns(Ok(runs)) => {
                self.runs = runs;
                self.clear_error(error_source(status::Service::Flows));
            }
            Update::FlowRuns(Err(text)) => self.fail(error_source(status::Service::Flows), text),
            Update::ActionLine(line) => {
                let line = plain(&line);
                if let Some(run) = self.run.as_mut() {
                    if let Some(output) = run.output.as_mut() {
                        output.push(line.clone());
                    }
                    push_line(run, &mut self.run_view, line);
                }
            }
            Update::ActionError(line) => {
                if let Some(run) = self.run.as_mut() {
                    push_line(run, &mut self.run_view, plain(&line));
                }
            }
            Update::ActionEnded(end) => return self.action_ended(end),
            Update::Asked(answer) => return self.sudo_answered(answer),
            Update::Nodes(Ok(mut rows)) => {
                rows.sort_by(|one, other| one.name.cmp(&other.name));
                self.nodes = rows;
                self.node_row = self.node_row.min(self.nodes.len().saturating_sub(1));
                self.nodes_ok = true;
                self.clear_error("nodes");
            }
            Update::Nodes(Err(text)) => {
                self.nodes_ok = false;
                self.fail("nodes", text);
            }
            Update::Files(rendered) => self.files = Some(rendered),
            Update::Intended(texts) => {
                self.intended = texts
                    .into_iter()
                    .map(|(name, text, syntax)| {
                        let since = match self.intended.get(&name) {
                            Some(kept) if kept.text == text => kept.since.clone(),
                            _ => self.clock.clone(),
                        };
                        (
                            name,
                            Intended {
                                text,
                                since,
                                syntax,
                            },
                        )
                    })
                    .collect();
            }
            Update::Checked(entries) => self.checked(entries),
            Update::TermOutput(id, bytes) => self.sessions.output(id, &bytes),
            Update::TermEnded(id, code) => self.sessions.ended(id, code),
        }
        Vec::new()
    }

    fn action_ended(&mut self, end: End) -> Vec<Command> {
        let Some(command) = self.refused_sudo(end) else {
            let stopped = matches!(end, End::Stopped | End::NotStopped { .. });
            let unknown = self
                .pushed_device()
                .filter(|device| stopped && !self.run_says_pushed(device));
            let collect = self.checking().then(|| Command::Collect(check_folder()));
            self.end_run(end);
            if let (Some(device), Some(run)) = (unknown, self.run.as_mut()) {
                push_line(run, &mut self.run_view, device::not_known_line(&device));
            }
            return collect.into_iter().collect();
        };
        self.sessions.leave();
        vec![Command::AskSudo(vec![
            format!("nobs: {command} runs containerlab with sudo;"),
            "      sudo asks for your password, nobs never sees it".to_string(),
        ])]
    }

    fn refused_sudo(&self, end: End) -> Option<String> {
        let run = self
            .run
            .as_ref()
            .filter(|run| end == End::Exited(1) && run.state == RunState::Running && !run.asked)?;
        let (action, _) = self.sudo_action(run)?;
        let command = action.words().join(" ");
        run.lines
            .contains(&sudo_refused_line(&command))
            .then_some(command)
    }

    fn sudo_action(&self, run: &Run) -> Option<(&'static Action, Vec<Vec<OsString>>)> {
        ACTIONS
            .iter()
            .filter(|action| action.sudo)
            .find_map(|action| {
                pieces(action, &run.target, self)
                    .filter(|args| joined(args) == run.command)
                    .map(|args| (action, args))
            })
    }

    fn checking(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|run| run.hands_back == HandsBack::Folder)
    }

    fn run_says_pushed(&self, name: &str) -> bool {
        let Some(count) = self.intended_count(name) else {
            return false;
        };
        let line = device::pushed_line(name, count);
        self.run
            .as_ref()
            .is_some_and(|run| run.lines.contains(&line))
    }

    fn intended_count(&self, name: &str) -> Option<usize> {
        Some(intended::line_count(self.intended_text(name)?))
    }

    fn pushed_device(&self) -> Option<String> {
        let run = self
            .run
            .as_ref()
            .filter(|run| run.hands_back == HandsBack::Folder)?;
        match &run.target {
            Target::Device(name) => Some(name.clone()),
            _ => None,
        }
    }

    fn checked(&mut self, entries: Vec<(String, Result<Vec<String>, String>)>) {
        let refused = device::Error::AuthenticationFailed.to_string();
        let typed = self.run.as_ref().is_some_and(|run| run.typed);
        for (device, fetched) in entries {
            match fetched {
                Ok(lines) => {
                    self.fetch_errors.remove(&device);
                    let target = Target::Device(device.clone());
                    self.failed.retain(|held| *held != target);
                    let fetched = self.clock.clone();
                    self.configs.insert(device, Config { lines, fetched });
                }
                Err(words) => {
                    if typed && words == refused {
                        self.login = Login::default();
                    }
                    self.fetch_errors.insert(device, words);
                }
            }
        }
    }

    fn sudo_answered(&mut self, answer: Result<bool, String>) -> Vec<Command> {
        let Some(run) = self.run.as_ref() else {
            return Vec::new();
        };
        let target = run.target.clone();
        let Some((action, args)) = self.sudo_action(run) else {
            return Vec::new();
        };
        let command = action.words().join(" ");
        let line = match (answer, allowed(action, self)) {
            (Ok(true), Ok(allowed)) => {
                let commands =
                    self.start_run(allowed, args, target, action.hands_back, Login::default());
                if let Some(run) = self.run.as_mut() {
                    run.asked = true;
                }
                return commands;
            }
            (Ok(true), Err(text)) => format!("nobs: {text}; nothing ran"),
            (Ok(false), _) => format!("nobs: {command}: sudo got no password; nothing ran"),
            (Err(error), _) => format!("nobs: {command}: cannot run sudo: {error}; nothing ran"),
        };
        if let Some(run) = self.run.as_mut() {
            run.state = RunState::NotRun;
            run.lines.clear();
            push_line(run, &mut self.run_view, line);
            run.ended = Some(self.now);
        }
        Vec::new()
    }

    fn end_run(&mut self, end: End) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        run.state = RunState::Ended(end);
        run.ended = Some(self.now);
        if let End::NotStopped { group } = end {
            push_line(
                run,
                &mut self.run_view,
                format!("nobs: {}", not_stopped(group)),
            );
        }
        let output = run.output.take();
        if let (Some(lines), Target::Device(device)) = (output, &run.target) {
            match end {
                End::Exited(0) => {
                    let fetched = self.clock.clone();
                    self.configs
                        .insert(device.clone(), Config { lines, fetched });
                    self.fetch_errors.remove(device);
                }
                End::Exited(code) => {
                    let words = fetch_failure(device, &run.lines, code);
                    self.fetch_errors.insert(device.clone(), words);
                }
                End::Stopped | End::NotStopped { .. } => {}
            }
        }
        let marked = run.target.device().map_or_else(
            || run.target.clone(),
            |name| Target::Device(name.to_string()),
        );
        if end == End::Exited(0) {
            self.failed.retain(|held| *held != marked);
        } else if !self.failed.contains(&marked) {
            self.failed.push(marked);
        }
        let refused = run.target.device().is_some_and(|name| {
            run.lines.last()
                == Some(&device::error_line(
                    name,
                    &device::Error::AuthenticationFailed,
                ))
        });
        if run.typed && end == End::Exited(1) && refused {
            self.login = Login::default();
        }
        if self.quitting {
            self.quit = true;
        } else if let Some(Pick::AfterTheStop(index)) = self.pick {
            if let End::NotStopped { group } = end {
                self.pick = None;
                self.not_opened(index, &not_stopped(group));
            } else {
                self.pick = Some(Pick::Ready(index));
            }
        }
    }

    fn active(&self) -> Option<&Run> {
        self.run
            .as_ref()
            .filter(|run| matches!(run.state, RunState::Running | RunState::Stopping))
    }

    fn stop(&mut self) -> Vec<Command> {
        self.question = None;
        if let Some(run) = self.run.as_mut() {
            run.state = RunState::Stopping;
        }
        vec![Command::Stop]
    }

    fn answer(&mut self, question: Question, key: KeyEvent) -> Answer {
        let yes = key.code == KeyCode::Char('y')
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match question {
            Question::Pending {
                args,
                target,
                login: Some(login),
                hands_back,
                allowed,
                ..
            } if yes => {
                let commands = self.login_then(Then::Run(hands_back, allowed), args, target, login);
                self.came_of(commands)
            }
            Question::Pending {
                args,
                target,
                login: None,
                hands_back,
                allowed,
                ..
            } if yes => {
                Answer::Did(self.start_run(allowed, args, target, hands_back, Login::default()))
            }
            Question::Pending { args, .. } => Answer::Said(format!("not run: {}", words(&args))),
            Question::Quit { .. } if yes => {
                self.pick = None;
                if self.active().is_some() {
                    self.quitting = true;
                    return Answer::Did(self.close_and_stop());
                }
                self.quit = true;
                Answer::Did(self.quit_commands())
            }
            Question::Open { index, .. } if yes => {
                if self.active().is_some() {
                    self.pick = Some(Pick::AfterTheStop(index));
                    return Answer::Did(self.close_and_stop());
                }
                self.pick = Some(Pick::Ready(index));
                Answer::Did(self.sessions.close_live())
            }
            Question::Quit { .. } | Question::Open { .. } => Answer::Did(Vec::new()),
        }
    }

    fn close_and_stop(&mut self) -> Vec<Command> {
        let mut commands = self.sessions.close_live();
        commands.extend(self.stop());
        commands
    }

    fn came_of(&mut self, commands: Vec<Command>) -> Answer {
        let opened = self.question.is_some() || self.typing() || self.in_session();
        if opened || !commands.is_empty() {
            return Answer::Did(commands);
        }
        self.notice.take().map_or(Answer::Idle, Answer::Said)
    }

    fn quit_commands(&mut self) -> Vec<Command> {
        let mut commands = self.sessions.close_live();
        commands.push(Command::Quit);
        commands
    }

    fn keep_login(&mut self, login: &Login) -> bool {
        let typed = *login != Login::default();
        if typed {
            self.login = login.clone();
        }
        typed
    }

    fn start_run(
        &mut self,
        allowed: Allowed,
        args: Vec<Vec<OsString>>,
        target: Target,
        hands_back: HandsBack,
        login: Login,
    ) -> Vec<Command> {
        let typed = self.keep_login(&login);
        let said = words(&args);
        let said = match target {
            Target::Stack(index) => match self.stacks.get(index) {
                Some(stack) => format!("{} {said}", joined(&[vec![stack.name.clone().into()]])),
                None => said,
            },
            _ => said,
        };
        self.run = Some(Run {
            words: said,
            command: joined(&args),
            target,
            lines: Vec::new(),
            output: (hands_back == HandsBack::Lines).then(Vec::new),
            hands_back,
            started: self.now,
            ended: None,
            state: RunState::Running,
            typed,
            asked: false,
        });
        self.run_view = RunView {
            drawn: self.run_view.drawn,
            ..RunView::default()
        };
        self.run_pane = true;
        vec![Command::Run {
            program: self.program.clone(),
            args: flat(&args),
            login,
            allowed,
        }]
    }

    fn act(
        &mut self,
        action: &'static Action,
        mut args: Vec<Vec<OsString>>,
        target: Target,
        login: Login,
    ) -> Vec<Command> {
        let login = if action.login {
            login
        } else {
            Login::default()
        };
        let allowed = match allowed(action, self) {
            Ok(allowed) => allowed,
            Err(text) => {
                self.notice = Some(text);
                return Vec::new();
            }
        };
        let asks = verdict(action, self) == Verdict::Ask;
        if asks && !action.writes() {
            args.push(vec![OsString::from(YES)]);
        }
        let text = match action.ask {
            Ask::No | Ask::Yes | Ask::Saying(_) if !asks => {
                let mut commands = self.start_run(allowed, args, target, action.hands_back, login);
                if action.hands_back == HandsBack::Lines {
                    self.tab = Tab::Config;
                    commands.push(Command::OpenTab(Tab::Config));
                }
                return commands;
            }
            Ask::No | Ask::Yes | Ask::Always | Ask::Saying(_) => {
                question(action, &target, self, "")
            }
            Ask::Push => {
                let Some(detail) = self.push_detail(&target) else {
                    return Vec::new();
                };
                question(action, &target, self, &detail)
            }
            Ask::Flap => {
                let Target::Interface { device, interface } = target else {
                    return Vec::new();
                };
                if let Some(unfit) = self.unfit(&device, &interface) {
                    self.notice = Some(device::unfit_line(&device, &unfit));
                    return Vec::new();
                }
                let (form_down, form_times) = if simulated(self) {
                    simulated_flap()
                } else {
                    (device::FLAP_DELAY, device::FLAP_COUNT)
                };
                let interfaces = if self.on_interface_row() {
                    vec![interface]
                } else {
                    self.flap_choices(&device)
                };
                self.flap = Some(FlapForm {
                    device,
                    field: if interfaces.len() > 1 { 0 } else { 1 },
                    interfaces,
                    chosen: 0,
                    down: form_down.to_string(),
                    times: form_times.to_string(),
                    login,
                });
                return Vec::new();
            }
            Ask::Text => {
                self.ask(Then::Act(action), args, target, Step::Command, login);
                return Vec::new();
            }
        };
        self.question = Some(Question::Pending {
            command: shown_command(&args),
            args,
            target,
            text: format!("{text} y/n"),
            login: action.login.then_some(login),
            hands_back: action.hands_back,
            allowed,
        });
        Vec::new()
    }

    fn push_detail(&self, target: &Target) -> Option<String> {
        let Target::Device(name) = target else {
            return None;
        };
        let lines = counted(self.intended_count(name)?, "line");
        let state = match self.agreement(name) {
            Agreement::Unknown => String::new(),
            Agreement::Failed => ", state not known".to_string(),
            Agreement::InSync => ", 0 missing".to_string(),
            Agreement::Missing(count) => format!(", {count} missing"),
        };
        Some(format!("{lines}{state}"))
    }

    fn ask(
        &mut self,
        then: Then,
        args: Vec<Vec<OsString>>,
        target: Target,
        step: Step,
        typed: Login,
    ) {
        let text = TypedText {
            text: Some(String::new()),
            typing: true,
        };
        self.asked = Some(Asked {
            args,
            target,
            text,
            step,
            then,
            typed,
        });
    }

    fn ask_login_then(
        &mut self,
        then: Then,
        args: Vec<Vec<OsString>>,
        target: Target,
    ) -> Vec<Command> {
        let login = self.login.clone();
        if !then.login() {
            return self.proceed(then, args, target, login);
        }
        self.login_then(then, args, target, login)
    }

    fn login_then(
        &mut self,
        then: Then,
        args: Vec<Vec<OsString>>,
        target: Target,
        login: Login,
    ) -> Vec<Command> {
        match self.asked_step(&login) {
            Some(step) => {
                self.ask(then, args, target, step, login);
                Vec::new()
            }
            None => self.proceed(then, args, target, login),
        }
    }

    fn proceed(
        &mut self,
        then: Then,
        args: Vec<Vec<OsString>>,
        target: Target,
        login: Login,
    ) -> Vec<Command> {
        match then {
            Then::Act(action) => self.act(action, args, target, login),
            Then::Terminal(allowed) => self.open_terminal(allowed, args, target, login),
            Then::Run(hands_back, allowed) => {
                self.start_run(allowed, args, target, hands_back, login)
            }
        }
    }

    fn open_terminal(
        &mut self,
        allowed: Allowed,
        args: Vec<Vec<OsString>>,
        target: Target,
        login: Login,
    ) -> Vec<Command> {
        let (device, dir) = match target {
            Target::Device(device) => (device, self.lab.as_ref().map(|lab| lab.dir.clone())),
            Target::Service(service) => (
                service_session(&service),
                self.stacks
                    .get(self.selected)
                    .map(|stack| stack.path.clone()),
            ),
            _ => return Vec::new(),
        };
        let Some(dir) = dir else {
            return Vec::new();
        };
        self.keep_login(&login);
        let (id, limited) = self.sessions.open(&device);
        let mut commands = Vec::new();
        if let Some((close, name)) = limited {
            self.notice = Some(format!(
                "closed the terminal session of {name}: the limit of four"
            ));
            commands.push(close);
        }
        commands.extend(self.show_terminal());
        commands.push(Command::TermOpen {
            id,
            program: self.program.clone(),
            args: flat(&args),
            dir,
            size: self.sessions.size(),
            login,
            allowed,
        });
        commands
    }

    fn type_in_terminal(&mut self) -> Answer {
        let allowed = match allowed(&SHELL, self) {
            Ok(allowed) if self.can_type_in_terminal() => allowed,
            _ => return self.blocked(&SHELL).map_or(Answer::Idle, Answer::Said),
        };
        let Some(target) = self.action_target(SHELL.row) else {
            return Answer::Idle;
        };
        let Target::Device(device) = &target else {
            return Answer::Idle;
        };
        if self.sessions.resume(device) {
            return Answer::Did(self.show_terminal());
        }
        match pieces(&SHELL, &target, self) {
            Some(args) => {
                let args = self.asked_in_terminal(&SHELL, args);
                let commands = self.ask_login_then(Then::Terminal(allowed), args, target);
                self.came_of(commands)
            }
            None => Answer::Idle,
        }
    }

    fn asked_in_terminal(
        &self,
        action: &Action,
        mut args: Vec<Vec<OsString>>,
    ) -> Vec<Vec<OsString>> {
        if verdict(action, self) == Verdict::Ask {
            args.retain(|piece| *piece != [OsString::from(YES)]);
        }
        args
    }

    fn show_terminal(&mut self) -> Vec<Command> {
        self.focus = Focus::Tabs;
        if self.tab == Tab::Terminal {
            return Vec::new();
        }
        self.kept_tab = self.tab;
        self.tab = Tab::Terminal;
        vec![Command::OpenTab(Tab::Terminal)]
    }

    fn open_service_shell(
        &mut self,
        allowed: Allowed,
        args: Vec<Vec<OsString>>,
        target: Target,
    ) -> Vec<Command> {
        if let Target::Service(service) = &target {
            if self.sessions.resume(&service_session(service)) {
                return self.show_terminal();
            }
        }
        self.open_terminal(allowed, args, target, Login::default())
    }

    fn terminal_shown(&self) -> bool {
        matches!(self.workbench, Workbench::Devices | Workbench::Services)
            && self.tab == Tab::Terminal
    }

    pub(crate) fn drawn_session(&self) -> Option<&terminal::Session> {
        if !self.terminal_shown() {
            return None;
        }
        if self.workbench == Workbench::Services {
            return self
                .services
                .get(self.service)
                .and_then(|service| self.session_of(&service_session(&service.name)));
        }
        if self.device_note().is_some() {
            return None;
        }
        self.selected_device()
            .and_then(|device| self.session_of(&device.name))
    }

    pub(crate) fn device_note(&self) -> Option<String> {
        self.source_service
            .and_then(|service| self.absent_sentence(service))
            .or_else(|| self.source_note().map(str::to_string))
    }

    pub(crate) fn absent_sentence(&self, service: status::Service) -> Option<String> {
        absent(self.reach(service), status::row(service).word)
    }

    pub(crate) fn session_of(&self, device: &str) -> Option<&terminal::Session> {
        self.sessions.of(device)
    }

    pub(crate) fn terminal_live(&self) -> bool {
        self.drawn_session()
            .is_some_and(|session| session.state.marked())
    }

    pub(crate) fn set_terminal_size(&mut self, size: (u16, u16)) -> Vec<Command> {
        self.sessions.resize(size)
    }

    fn terminal_key(&mut self, code: KeyCode) -> Answer {
        let Some((id, device)) = self
            .drawn_session()
            .map(|session| (session.id, session.device.clone()))
        else {
            return Answer::Idle;
        };
        let up = match code {
            KeyCode::Char('c') => {
                let closed = self.sessions.close(id, Closed::ByYou);
                return Answer::sent(closed.into_iter().collect());
            }
            KeyCode::Char('k') | KeyCode::Up => true,
            KeyCode::Char('j') | KeyCode::Down => false,
            _ => return Answer::Idle,
        };
        let scrolls = self
            .drawn_session()
            .is_some_and(terminal::Session::can_scroll);
        Answer::changed(scrolls && self.sessions.scroll(&device, up, 1))
    }

    fn typed_key(&mut self, key: KeyEvent) -> Answer {
        let leaves = key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char(']' | '5'));
        let drawn = self
            .drawn_session()
            .is_some_and(|session| session.state.typed());
        if leaves || !drawn {
            self.sessions.leave();
            return Answer::Did(Vec::new());
        }
        if self.too_small() {
            return Answer::Idle;
        }
        let written = self.drawn_session().and_then(|session| session.write(key));
        Answer::sent(written.into_iter().collect())
    }

    fn step_aside(&mut self) -> Vec<Command> {
        if !(self.terminal_shown() && self.focus == Focus::List) {
            return Vec::new();
        }
        self.tab = self.kept_tab;
        vec![Command::OpenTab(self.tab)]
    }

    fn asked_step(&self, typed: &Login) -> Option<Step> {
        let found = |name: &str| (self.lookup)(name);
        let then_password = typed.password.is_none() && found(device::PASSWORD).is_none();
        match typed.user.clone().or_else(|| found(device::USER)) {
            None => Some(Step::User { then_password }),
            Some(user) => then_password.then_some(Step::Password { user }),
        }
    }

    pub(crate) fn action_target(&self, row: Row) -> Option<Target> {
        match row {
            Row::Stack if self.stack_actions_reach() => self.stack_drawn().map(Target::Stack),
            Row::Stack => None,
            Row::Service if self.title_row || !self.service_actions_reach() => None,
            Row::Service => self
                .services
                .get(self.service)
                .map(|service| Target::Service(service.name.clone())),
            Row::Device | Row::Node if !self.device_drawn() => None,
            Row::Device | Row::Node => self
                .selected_device()
                .map(|device| Target::Device(device.name.clone())),
            Row::Interface if !self.device_drawn() => None,
            Row::Interface => {
                let device = self.selected_device()?.name.clone();
                let mut rows = self.interfaces().into_iter().map(|row| row.name);
                let interface = if self.on_interface_row() {
                    rows.nth(self.interface_row())
                } else {
                    let first = self.flap_choices(&device).into_iter().next();
                    first.or_else(|| rows.next())
                }?;
                Some(Target::Interface { device, interface })
            }
            Row::Chapter => self.selected_chapter().map(Target::Chapter),
            Row::Lab(_) | Row::EveryNode => Some(Target::Lab),
        }
    }

    pub(crate) fn on_interface_row(&self) -> bool {
        self.workbench == Workbench::Devices
            && self.tab == Tab::Interfaces
            && self.focus == Focus::Tabs
            && !self.interfaces().is_empty()
    }

    pub(crate) fn is_loopback(&self, device: &str, interface: &str) -> bool {
        self.devices
            .iter()
            .filter(|known| known.name == device)
            .flat_map(|known| &known.interfaces)
            .any(|known| known.name == interface && known.role.as_deref() == Some("loopback"))
    }

    fn flap_choices(&self, device: &str) -> Vec<String> {
        self.interfaces()
            .into_iter()
            .map(|row| row.name)
            .filter(|name| !self.is_loopback(device, name) && self.unfit(device, name).is_none())
            .collect()
    }

    fn unfit(&self, name: &str, interface: &str) -> Option<device::Unfit> {
        let flap = device::Flap {
            interface,
            delay: Duration::from_secs(device::FLAP_DELAY),
            count: device::FLAP_COUNT,
        };
        device::unfit(self.driver(name)?, &flap)
    }

    pub(crate) fn flap_form(&self) -> Option<&FlapForm> {
        self.flap.as_ref()
    }

    fn flap_key(&mut self, code: KeyCode) -> Answer {
        match code {
            KeyCode::Esc => {
                return self.flap.take().map_or(Answer::Idle, |form| {
                    let (interface, device) = (form.interface(), &form.device);
                    Answer::Said(format!("not run: flap {interface} on {device}"))
                });
            }
            KeyCode::Enter => {
                return match self.flap.take() {
                    Some(form) => self.flap_entered(form),
                    None => Answer::Idle,
                };
            }
            _ => {}
        }
        let Some(form) = self.flap.as_mut() else {
            return Answer::Idle;
        };
        let first = if form.picks() { 0 } else { 1 };
        let last = form.interfaces.len().saturating_sub(1);
        let text = match form.field {
            1 => Some(&mut form.down),
            2 => Some(&mut form.times),
            _ => None,
        };
        match (code, text) {
            (KeyCode::Tab | KeyCode::Down, _) => moved((form.field + 1).min(2), &mut form.field),
            (KeyCode::BackTab | KeyCode::Up, _) => {
                moved(form.field.saturating_sub(1).max(first), &mut form.field)
            }
            (KeyCode::Right, None) => moved((form.chosen + 1).min(last), &mut form.chosen),
            (KeyCode::Left, None) => moved(form.chosen.saturating_sub(1), &mut form.chosen),
            (KeyCode::Char(digit), Some(text)) if digit.is_ascii_digit() && text.len() < 3 => {
                text.push(digit);
                Answer::Did(Vec::new())
            }
            (KeyCode::Backspace, Some(text)) => Answer::changed(text.pop().is_some()),
            _ => Answer::Idle,
        }
    }

    fn flap_entered(&mut self, form: FlapForm) -> Answer {
        let Some(action) = ACTIONS.iter().find(|action| action.ask == Ask::Flap) else {
            return Answer::Idle;
        };
        let target = Target::Interface {
            device: form.device.clone(),
            interface: form.interface().to_string(),
        };
        let (down, times) = (
            form.down.parse().unwrap_or(0),
            form.times.parse().unwrap_or(0),
        );
        let flap = device::Flap {
            interface: form.interface(),
            delay: Duration::from_secs(down),
            count: times,
        };
        let unfit = match self.driver(&form.device) {
            Some(driver) => device::unfit(driver, &flap),
            None if down == 0 => Some(device::Unfit::Delay),
            None if times == 0 => Some(device::Unfit::Count),
            None => None,
        };
        if let Some(unfit) = unfit {
            let text = device::unfit_line(&form.device, &unfit);
            self.flap = Some(form);
            return Answer::Said(text);
        }
        let allowed = match allowed(action, self) {
            Ok(allowed) => allowed,
            Err(text) => return Answer::Said(text),
        };
        let Some(mut args) = pieces(action, &target, self) else {
            return Answer::Said(need_text(action, Some(&target), self).to_string());
        };
        if simulated(self) {
            let up = cascade::seconds(cascade::FLAP_UP).unwrap_or(0.0) as u64;
            args.extend([
                pair("--up-duration", cascade::FLAP_UP.to_string()),
                pair("--down-duration", format!("{down}s")),
                pair("--duration", format!("{}s", (down + up) * u64::from(times))),
            ]);
        } else {
            if down != device::FLAP_DELAY {
                args.push(pair("--delay", down.to_string()));
            }
            if times != device::FLAP_COUNT {
                args.push(pair("--count", times.to_string()));
            }
        }
        if verdict(action, self) != Verdict::Ask {
            let login = Login::default();
            return Answer::Did(self.start_run(allowed, args, target, action.hands_back, login));
        }
        let effect = FlapForm::effect(down, times);
        self.question = Some(Question::Pending {
            text: format!("{} y/n", question(action, &target, self, &effect)),
            command: shown_command(&args),
            args,
            target,
            login: (!simulated(self)).then_some(form.login),
            hands_back: action.hands_back,
            allowed,
        });
        Answer::Did(Vec::new())
    }

    fn absent_notice(&self, typed: char) -> Option<String> {
        let unfit = ACTIONS
            .iter()
            .find(|a| a.key == typed && a.workbench == self.workbench);
        let elsewhere = ACTIONS.iter().chain([&SHELL]).find(|a| a.key == typed);
        match (unfit, elsewhere) {
            (Some(action), _) => Some(need_text(action, None, self).to_string()),
            (None, Some(action)) => Some(works_on(action)),
            (None, None) => None,
        }
    }

    fn run_pane_notice(&self, typed: char) -> Option<String> {
        let shell = (typed == SHELL.key && self.workbench == SHELL.workbench).then_some(&SHELL);
        let here = ACTIONS
            .iter()
            .find(|a| a.key == typed && a.workbench == self.workbench && fits(a, self))
            .or(shell);
        let Some(action) = here else {
            return self.absent_notice(typed);
        };
        self.cannot_run(action)
    }

    fn action_key(&mut self, code: KeyCode) -> Option<Answer> {
        let KeyCode::Char(typed) = code else {
            return None;
        };
        let here = ACTIONS.iter().find(|action| {
            action.key == typed && action.workbench == self.workbench && fits(action, self)
        });
        let shell_here = typed == SHELL.key && self.workbench == SHELL.workbench;
        let Some(action) = here else {
            let absent = self.absent_notice(typed).filter(|_| !shell_here);
            return absent.map(Answer::Said);
        };
        if action.row == Row::Stack && !self.stack_actions_reach() {
            return None;
        }
        if action.row == Row::Service && !self.service_actions_reach() {
            return None;
        }
        let allowed = match allowed(action, self) {
            Ok(allowed) => allowed,
            Err(text) => return Some(Answer::Said(text)),
        };
        let Some(target) = self.action_target(action.row) else {
            return Some(Answer::Said(works_on(action)));
        };
        let running = self.active().map(|run| run.words.clone());
        Some(match (pieces(action, &target, self), running) {
            (Some(args), _) if action.words() == EXEC => {
                let args = self.asked_in_terminal(action, args);
                let commands = self.open_service_shell(allowed, args, target);
                self.came_of(commands)
            }
            (Some(_), Some(words)) => {
                Answer::Said(format!("one action at a time: {words} is running"))
            }
            (Some(args), None) => {
                let commands = self.ask_login_then(Then::Act(action), args, target);
                self.came_of(commands)
            }
            (None, _) if action.row == Row::Stack => {
                Answer::Said(self.stack_notice(action, &target))
            }
            (None, _) => Answer::Said(need_text(action, Some(&target), self).to_string()),
        })
    }

    fn lab_key(&mut self, code: KeyCode) -> Answer {
        if !self.lab_pane_can_step() {
            return Answer::Idle;
        }
        if self.focus == Focus::Lines {
            return match code {
                KeyCode::Char('j') | KeyCode::Down => moved(
                    (self.lab_scroll + 1).min(self.lab_overflow),
                    &mut self.lab_scroll,
                ),
                KeyCode::Char('k') | KeyCode::Up => {
                    moved(self.lab_scroll.saturating_sub(1), &mut self.lab_scroll)
                }
                _ => Answer::Idle,
            };
        }
        if self.focus == Focus::Tabs {
            let last = self.nodes.len().saturating_sub(1);
            return match code {
                KeyCode::Char('j') | KeyCode::Down => {
                    moved((self.node_row + 1).min(last), &mut self.node_row)
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    moved(self.node_row.saturating_sub(1), &mut self.node_row)
                }
                _ => Answer::Idle,
            };
        }
        let chapters = self.chapters();
        let next = match code {
            KeyCode::Char('j') | KeyCode::Down => {
                chapters.into_iter().find(|index| *index > self.chapter)
            }
            KeyCode::Char('k') | KeyCode::Up => chapters
                .into_iter()
                .rev()
                .find(|index| *index < self.chapter),
            _ => None,
        };
        let Some(index) = next else {
            return Answer::Idle;
        };
        self.chapter = index;
        self.lab_scroll = 0;
        Answer::Did(Vec::new())
    }

    fn fail(&mut self, source: &str, text: String) {
        self.fail_on(None, source, text);
    }

    fn fail_on(&mut self, row: Option<usize>, source: &str, text: String) {
        let entry = (row, source.to_string(), text, self.now);
        let same = |held: &&mut (Option<usize>, String, String, Instant)| {
            held.0 == row && held.1 == source
        };
        match self.errors.iter_mut().find(same) {
            Some(held) => *held = entry,
            None => self.errors.push(entry),
        }
    }

    fn clear_error(&mut self, source: &str) {
        self.clear_error_on(None, source);
    }

    fn clear_error_on(&mut self, row: Option<usize>, source: &str) {
        self.errors
            .retain(|(at, held, ..)| *at != row || held != source);
    }

    fn answered<T>(&mut self, index: usize, source: &str, answer: Result<T, String>) -> Option<T> {
        match answer {
            Ok(value) => {
                self.clear_error_on(Some(index), source);
                Some(value)
            }
            Err(text) => {
                self.fail_on(Some(index), source, text);
                None
            }
        }
    }

    fn shown_error(&self) -> Option<usize> {
        self.errors.iter().position(|(row, ..)| {
            self.chooser || row.is_none_or(|index| self.in_open_folder(index))
        })
    }

    fn dismiss_error(&mut self) -> Answer {
        let Some(at) = self.shown_error() else {
            return Answer::Idle;
        };
        self.errors.remove(at);
        Answer::Did(Vec::new())
    }

    fn is_selected(&self, device: &str) -> bool {
        self.selected_device()
            .is_some_and(|selected| selected.name == device)
    }

    pub fn chooser(&self) -> bool {
        self.chooser
    }

    fn in_first_chooser(&self) -> bool {
        self.chooser && !self.chooser_reopened()
    }

    pub(crate) fn chooser_reopened(&self) -> bool {
        self.chooser_row.is_some()
    }

    pub fn workbench(&self) -> Workbench {
        self.workbench
    }

    pub fn focus(&self) -> Focus {
        self.focus
    }

    pub fn tab(&self) -> Tab {
        if self.workbench == Workbench::Observability {
            self.view
        } else {
            self.tab
        }
    }

    pub fn stacks(&self) -> &[Stack] {
        &self.stacks
    }

    pub fn stack_state(&self, index: usize) -> &StackState {
        self.states.get(index).unwrap_or(&StackState::Unknown)
    }

    pub fn selected_stack(&self) -> usize {
        self.chooser_row.unwrap_or(self.selected)
    }

    pub fn sonda_address(&self, index: usize) -> String {
        sonda_url(self.server.as_deref(), self.stacks.get(index))
    }

    pub fn typing(&self) -> bool {
        self.asked.is_some()
            || self.flap.is_some()
            || self.device_filter.typing
            || self.device_logs.filter.typing
            || self.lab_logs.filter.typing
            || self.config_filter.typing
            || self.alert_filter.typing
            || self.metrics_filter.typing
            || self.logs.as_ref().is_some_and(|logs| logs.filter.typing)
    }

    pub(crate) fn entry(&self) -> Option<(&str, &str)> {
        let asked = self
            .asked
            .as_ref()
            .filter(|asked| asked.step == Step::Command)?;
        let Target::Device(device) = &asked.target else {
            return None;
        };
        Some((device, asked.text.text.as_deref().unwrap_or_default()))
    }

    pub(crate) fn login_entry(&self) -> Option<LoginEntry<'_>> {
        let asked = self.asked.as_ref()?;
        let text = asked.text.text.as_deref().unwrap_or_default();
        let command_follows = matches!(asked.then, Then::Act(action) if action.ask == Ask::Text);
        match &asked.step {
            Step::User { then_password } => Some(LoginEntry::User {
                text,
                next: *then_password || command_follows,
            }),
            Step::Password { user } => Some(LoginEntry::Password {
                user,
                dots: text.chars().count(),
                next: command_follows,
            }),
            Step::Command => None,
        }
    }

    pub fn typed_filter(&self) -> Option<&str> {
        if self.device_filter.typing {
            return self.device_filter.text.as_deref();
        }
        if self.device_logs.filter.typing {
            return self.device_logs.filter.text.as_deref();
        }
        if self.lab_logs.filter.typing {
            return self.lab_logs.filter.text.as_deref();
        }
        if self.config_filter.typing {
            return self.config_filter.text.as_deref();
        }
        if self.alert_filter.typing {
            return self.alert_filter.text.as_deref();
        }
        if self.metrics_filter.typing {
            return self.metrics_filter.text.as_deref();
        }
        self.logs
            .as_ref()
            .filter(|logs| logs.filter.typing)
            .and_then(|logs| logs.filter.text.as_deref())
    }

    pub(crate) fn set_mark(&self, marked: MarkedBox) -> SetMark {
        let devices = self.devices.len();
        let (filter, (left, all), windowed) = match (marked, self.workbench, self.tab()) {
            (MarkedBox::DeviceList, ..) => (
                Some(&self.device_filter),
                (self.visible_devices().len(), devices),
                false,
            ),
            (_, Workbench::Devices, Tab::Overview | Tab::Timeline) => (None, (0, 0), true),
            (_, Workbench::Devices, Tab::Logs) => (
                Some(&self.device_logs.filter),
                self.stream_count(&self.device_logs),
                true,
            ),
            (_, Workbench::Devices, Tab::Config) => {
                (Some(&self.config_filter), self.config_count(), false)
            }
            (_, Workbench::Services, Tab::Logs) => (
                self.logs.as_ref().map(|logs| &logs.filter),
                self.logs
                    .as_ref()
                    .map_or((0, 0), |logs| (logs.shown(), logs.lines.len())),
                false,
            ),
            (_, Workbench::Observability, Tab::Logs) => (
                Some(&self.lab_logs.filter),
                self.stream_count(&self.lab_logs),
                true,
            ),
            (_, Workbench::Observability, Tab::Metrics) => (
                Some(&self.metrics_filter),
                (
                    self.visible_metric_devices().len(),
                    if self.metrics_listed() { devices } else { 0 },
                ),
                true,
            ),
            (_, Workbench::Observability, _) => (
                Some(&self.alert_filter),
                (self.visible_alerts().len(), self.shown_alerts().len()),
                false,
            ),
            _ => return SetMark::default(),
        };
        let noted = self.workbench == Workbench::Devices && self.device_note().is_some();
        let filter = filter.and_then(TypedText::set);
        SetMark {
            filter: filter.map(|text| format!("/{text}")),
            count: filter
                .filter(|_| all > 0 && !noted)
                .map(|_| format!("{left} of {all}")),
            window: (windowed && self.window != WINDOW_MINUTES)
                .then(|| format!("last {}", devices::window_text(self.window))),
        }
    }

    fn stream_count(&self, stream: &LogStream) -> (usize, usize) {
        if self.log_lines_shown() {
            (stream.shown().len(), stream.lines.len())
        } else {
            (0, 0)
        }
    }

    fn config_count(&self) -> (usize, usize) {
        if let Some(view) = self.intended_view() {
            let left = view.rows.iter().filter(|(mark, _)| *mark != '-').count();
            return (left, view.lines);
        }
        self.config().map_or((0, 0), |(_, kept, shown, _)| {
            (shown.len(), kept.map_or(0, |kept| kept.lines.len()))
        })
    }

    pub fn services(&self) -> &[Service] {
        &self.services
    }

    pub fn selected_service(&self) -> usize {
        self.service
    }

    pub fn logs(&self) -> Option<(&str, Vec<&str>, bool, usize)> {
        self.logs.as_ref().map(|logs| {
            let lines = logs
                .lines
                .iter()
                .filter(|line| logs.filter.matches(stamped(line).1))
                .map(String::as_str)
                .collect();
            (logs.service.as_str(), lines, logs.following, logs.scroll)
        })
    }

    pub fn sonda(&self) -> &data::Model {
        &self.sonda
    }

    pub fn error(&self) -> Option<(&str, &str, Instant)> {
        self.shown_error().map(|index| {
            let (_, source, text, at) = &self.errors[index];
            (source.as_str(), text.as_str(), *at)
        })
    }

    pub fn help(&self) -> bool {
        self.help
    }

    #[cfg(test)]
    pub(crate) fn clear_notice(&mut self) {
        self.notice = None;
    }

    pub(crate) fn help_all(&self) -> bool {
        self.help_all
    }

    pub(crate) fn menu(&self) -> Option<usize> {
        self.menu
    }

    pub(crate) fn menu_rows(&self) -> Vec<(Action, Option<String>)> {
        if self.sonda_place() {
            let unselected = self.sonda.selected().is_none();
            return SONDA_ACTIONS
                .map(|action| {
                    let reason = self.denied(&action).or_else(|| {
                        (action.key == 'd' && unselected).then(|| SCENARIO.to_string())
                    });
                    (action, reason)
                })
                .into();
        }
        if let Some(ons) = self.menu_on() {
            return ons
                .iter()
                .flat_map(|on| core_actions::ACTIONS.iter().filter(|entry| entry.on == *on))
                .map(|entry| self.table_row(entry))
                .collect();
        }
        let shell = (!self.chooser && self.workbench == SHELL.workbench).then_some(SHELL);
        let follow = (!self.chooser
            && self.workbench == FOLLOW.workbench
            && self.service_actions_reach()
            && self.can_open_logs())
        .then_some(FOLLOW);
        ACTIONS
            .into_iter()
            .filter(|action| !self.chooser && action.workbench == self.workbench)
            .filter(|action| fits(action, self))
            .filter(|action| action.row != Row::Stack || self.stack_actions_reach())
            .filter(|action| action.row != Row::Service || self.service_actions_reach())
            .chain(shell)
            .chain(follow)
            .map(|action| {
                let reason = self.cannot_run(&action);
                (action, reason)
            })
            .collect()
    }

    fn menu_on(&self) -> Option<&'static [On]> {
        match self.workbench {
            _ if self.chooser => None,
            Workbench::Devices if self.on_interface_row() => Some(&[On::Interface, On::Device]),
            Workbench::Devices => Some(&[On::Device, On::Interface]),
            Workbench::Observability => Some(&[On::Alert]),
            Workbench::Services | Workbench::Lab => None,
        }
    }

    fn table_row(&self, entry: &'static core_actions::Action) -> (Action, Option<String>) {
        let screen = ACTIONS
            .into_iter()
            .chain([SHELL])
            .find(|action| action.workbench == self.workbench && action.name == entry.name);
        if let Some(action) = screen {
            let reason = self.cannot_run(&action);
            return (action, reason);
        }
        let action = Action {
            key: ' ',
            workbench: self.workbench,
            row: Row::Device,
            name: entry.name,
            flags: &[],
            hint: entry.name,
            ask: Ask::No,
            sudo: false,
            hands_back: HandsBack::Nothing,
            login: false,
        };
        let reason = self.denied(&action).unwrap_or_else(|| self.typed(entry));
        (action, Some(reason))
    }

    fn typed(&self, entry: &core_actions::Action) -> String {
        let command = if entry.commands.contains(&FLAP_SIMULATED) && simulated(self) {
            FLAP_SIMULATED
        } else {
            entry.commands[0]
        };
        format!("type nobs {}", command.join(" "))
    }

    pub(crate) fn menu_typed(&self, action: &Action) -> Option<String> {
        if action.key == ' ' {
            return None;
        }
        self.menu_on()?
            .iter()
            .flat_map(|on| core_actions::ACTIONS.iter().filter(|entry| entry.on == *on))
            .find(|entry| entry.name == action.name)
            .map(|entry| self.typed(entry))
    }

    pub(crate) fn menu_words(&self, action: &Action) -> String {
        let service = self
            .services
            .get(self.service)
            .map_or("", |service| service.name.as_str());
        let doing = match (action.row, action.key) {
            (Row::Stack, key) => {
                let verb = match key {
                    'u' => "start",
                    'd' => "stop",
                    'X' => "remove",
                    'R' => "reset",
                    'p' => "check",
                    _ => "show",
                };
                format!("{verb} every service of {}", self.stack_name())
            }
            (Row::Service, _) if action.words() == EXEC => match self.session_word(action) {
                Some(word) => word.to_string(),
                None => format!("open a shell in {service}"),
            },
            (Row::Service, key) if key == FOLLOW.key => {
                format!("{} the logs of {service}", keymap::logs_word(self))
            }
            (Row::Service, _) => format!("restart {service}"),
            (Row::Node, key) if key == SHELL.key => {
                let word = self.session_word(action);
                return word.unwrap_or(action.hint).to_string();
            }
            (Row::Device, _) if action.ask == Ask::Yes => match self.selected_device() {
                Some(device) if device.maintenance => format!("clear on {}", device.name),
                Some(device) => format!("set on {}", device.name),
                None => return action.hint.to_string(),
            },
            _ => return action.hint.to_string(),
        };
        format!("{}: {doing}", action.hint)
    }

    fn session_word(&self, action: &Action) -> Option<&'static str> {
        let name = match self.action_target(action.row)? {
            Target::Device(device) => device,
            Target::Service(service) => service_session(&service),
            _ => return None,
        };
        self.session_of(&name)
            .map(|session| keymap::session_word(session.state))
    }

    fn stack_name(&self) -> String {
        self.stack_drawn()
            .map(|index| self.stacks[index].name.clone())
            .or_else(|| self.lab_name())
            .unwrap_or_default()
    }

    fn service_actions_reach(&self) -> bool {
        self.stacks
            .get(self.selected)
            .is_some_and(runs_service_actions)
            && (self.stack_actions_reach() || self.tab == Tab::Terminal)
    }

    pub(crate) fn title_row(&self) -> bool {
        self.title_row
    }

    fn denied(&self, action: &Action) -> Option<String> {
        match verdict(action, self) {
            Verdict::Deny(text) => Some(text),
            Verdict::Run | Verdict::Ask => None,
        }
    }

    fn cannot_run(&self, action: &Action) -> Option<String> {
        let follows = action.key == FOLLOW.key;
        let blocked = if follows {
            self.denied(action)
        } else {
            self.blocked(action)
        };
        if blocked.is_some() {
            return blocked;
        }
        if self.focus == Focus::Run {
            return Some(format!(
                "{} {}: Esc back to the list first",
                action.key, action.hint
            ));
        }
        let idle = follows
            && match Place::of(self) {
                Place::ServiceLogs => !self.logs_can_pause(),
                place => place == Place::Terminal,
            };
        idle.then(|| nothing_to_do(action))
    }

    fn blocked(&self, action: &Action) -> Option<String> {
        if let Some(text) = self.denied(action) {
            return Some(text);
        }
        let Some(target) = self.action_target(action.row) else {
            return Some(works_on(action));
        };
        let needs = || need_text(action, Some(&target), self).to_string();
        if action.key == SHELL.key && action.workbench == SHELL.workbench {
            return (!self.can_type_in_terminal()).then(needs);
        }
        match pieces(action, &target, self) {
            None if action.row == Row::Stack => Some(self.stack_notice(action, &target)),
            None => Some(needs()),
            Some(_) if action.words() == EXEC => None,
            Some(_) => self
                .active()
                .map(|run| format!("one action at a time: {} is running", run.words)),
        }
    }

    fn stack_notice(&self, action: &Action, target: &Target) -> String {
        let need = need_text(action, Some(target), self);
        let mut notice = format!("{} {} {need}", action.key, action.hint);
        let chapter = matches!(target, Target::Stack(index)
            if self.stacks.get(*index).is_some_and(|stack| stack.kind == StackKind::BookLab));
        if chapter {
            notice.push_str("; a chapter has its actions in the lab workbench");
        }
        notice
    }

    fn menu_key(&mut self, code: KeyCode, row: usize) -> Answer {
        let rows = self.menu_rows();
        match code {
            KeyCode::Char('j') | KeyCode::Down => moved(
                Some((row + 1).min(rows.len().saturating_sub(1))),
                &mut self.menu,
            ),
            KeyCode::Char('k') | KeyCode::Up => moved(Some(row.saturating_sub(1)), &mut self.menu),
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => moved(None, &mut self.menu),
            KeyCode::Enter => {
                self.menu = None;
                match rows.into_iter().nth(row) {
                    Some((action, None)) => {
                        match self.workbench_key(KeyEvent::from(KeyCode::Char(action.key))) {
                            Answer::Idle => Answer::Said(nothing_to_do(&action)),
                            answer => answer,
                        }
                    }
                    Some((_, Some(reason))) => Answer::Said(reason),
                    None => Answer::Did(Vec::new()),
                }
            }
            _ => Answer::Idle,
        }
    }

    pub(crate) fn help_scroll(&self) -> usize {
        self.help_scroll
    }

    pub(crate) fn set_help_overflow(&mut self, rows: usize) {
        self.help_overflow = rows;
        self.help_scroll = self.help_scroll.min(rows);
    }

    pub(crate) fn overview_scroll(&self) -> usize {
        self.overview_scroll
    }

    pub(crate) fn set_overview_overflow(&mut self, lines: usize) {
        self.overview_overflow = lines;
        self.overview_scroll = self.overview_scroll.min(lines);
    }

    pub(crate) fn popup_scroll(&self) -> usize {
        self.popup_scroll
    }

    pub(crate) fn set_popup_overflow(&mut self, lines: usize) {
        self.popup_overflow = lines;
        self.popup_scroll = self.popup_scroll.min(lines);
    }

    pub(crate) fn lab_scroll(&self) -> usize {
        self.lab_scroll
    }

    pub(crate) fn set_lab_overflow(&mut self, lines: usize) {
        self.lab_overflow = lines;
        self.lab_scroll = self.lab_scroll.min(lines);
    }

    pub(crate) fn run_scroll(&self) -> usize {
        self.run_view.scroll
    }

    pub(crate) fn run_cut(&self) -> &[String] {
        &self.run_view.cut
    }

    pub(crate) fn run_drawn(&self) -> bool {
        self.run_view.drawn
    }

    pub(crate) fn run_overflow(&self) -> usize {
        self.run_view.overflow
    }

    pub(crate) fn run_rows(
        &self,
        width: usize,
        wrap: impl FnOnce(&Run, usize) -> Vec<ratatui::text::Line<'static>>,
    ) -> Option<Rc<[ratatui::text::Line<'static>]>> {
        let run = self.run.as_ref()?;
        let mut rows = self.run_view.rows.borrow_mut();
        if rows.as_ref().is_none_or(|(at, _)| *at != width) {
            *rows = Some((width, wrap(run, width).into()));
        }
        rows.as_ref().map(|(_, rows)| Rc::clone(rows))
    }

    pub(crate) fn set_run_view(&mut self, measure: Option<RunMeasure>) {
        let Some(measure) = measure else {
            self.run_view = RunView::default();
            if self.focus == Focus::Run {
                self.focus = self.first_focus();
            }
            return;
        };
        let view = &mut self.run_view;
        view.cut.clear();
        view.drawn = true;
        view.overflow = measure.overflow;
        let scroll = view
            .scroll
            .saturating_sub(measure.cut_rows)
            .min(measure.overflow);
        view.following = view.following || scroll == measure.overflow;
        view.scroll = if view.following {
            measure.overflow
        } else {
            scroll
        };
    }

    pub(crate) fn set_details_overflow(&mut self, lines: usize) {
        self.sonda.set_details_overflow(lines);
    }

    pub fn run_pane(&self) -> bool {
        self.run_pane
    }

    pub fn now(&self) -> Instant {
        self.now
    }

    pub fn theme(&self) -> Theme {
        self.theme
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub fn links(&self) -> bool {
        self.links
    }

    pub fn set_links(&mut self, on: bool) {
        self.links = on;
    }

    pub fn depends(&self, service: &str) -> Option<&[String]> {
        self.depends.as_ref()?.get(service).map(Vec::as_slice)
    }

    pub fn urls(&self) -> &Urls {
        &self.urls
    }

    pub fn clock(&self) -> &str {
        &self.clock
    }

    pub fn wall(&self) -> SystemTime {
        self.wall
    }

    pub(crate) fn wall_seconds(&self) -> i64 {
        since_1970(self.wall)
    }

    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    pub fn visible_devices(&self) -> Vec<usize> {
        self.devices_matching(&self.device_filter)
    }

    fn devices_matching(&self, filter: &TypedText) -> Vec<usize> {
        (0..self.devices.len())
            .filter(|index| filter.matches_any_case(&self.devices[*index].name))
            .collect()
    }

    pub fn selected_device(&self) -> Option<&Device> {
        self.devices.get(self.device)
    }

    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    pub fn device_rows(&self) -> Vec<devices::ListRow> {
        let visible = self.visible_devices();
        devices::list_rows(
            &self.names(),
            &self.devices,
            self.metrics.as_deref(),
            &self.found,
            self.alerts_ok.then_some(self.alerts.as_slice()),
        )
        .into_iter()
        .enumerate()
        .filter(|(index, _)| visible.contains(index))
        .map(|(_, row)| row)
        .collect()
    }

    pub fn source_note(&self) -> Option<&'static str> {
        if !self.devices.is_empty() {
            None
        } else if self.source_error.is_some() {
            Some("source of truth not opened")
        } else if !self.source {
            Some("no source of truth")
        } else if self.devices_at.is_none() {
            Some("no answer yet")
        } else {
            Some("no devices")
        }
    }

    pub fn devices_at(&self) -> Option<Instant> {
        self.devices_at
    }

    pub fn alerts(&self) -> &[Alert] {
        &self.alerts
    }

    pub fn alerts_ok(&self) -> bool {
        self.alerts_ok
    }

    pub fn found(&self) -> &[names::Kind] {
        &self.found
    }

    pub fn silences(&self) -> &[Silence] {
        &self.silences
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub(crate) fn metrics_ok(&self) -> bool {
        self.metrics.is_some()
    }

    pub fn shown_alerts(&self) -> &[Alert] {
        match self.reach(status::Service::Alerts) {
            Reach::Answers => &self.alerts,
            Reach::Unknown | Reach::NotInLab | Reach::StackDown | Reach::NoAnswer => &[],
        }
    }

    pub fn visible_alerts(&self) -> Vec<usize> {
        let names = self.names();
        self.shown_alerts()
            .iter()
            .enumerate()
            .filter(|(_, alert)| {
                let label = |name: &str| alert.labels.get(name).cloned().unwrap_or_default();
                [
                    label("alertname"),
                    label(&names.device),
                    label("severity"),
                    alert.state_word(),
                ]
                .iter()
                .any(|text| self.alert_filter.matches_any_case(text))
            })
            .map(|(index, _)| index)
            .collect()
    }

    pub(crate) fn selected_alert_row(&self) -> Option<usize> {
        kept_row(&self.visible_alerts(), |&index| {
            Some(&self.alerts[index].labels) == self.kept_alert.as_ref()
        })
    }

    pub fn selected_alert(&self) -> Option<&Alert> {
        let row = self.selected_alert_row()?;
        Some(&self.alerts[self.visible_alerts()[row]])
    }

    fn keep_alert(&mut self) {
        if self.workbench != Workbench::Observability {
            return;
        }
        if let Some(alert) = self.selected_alert() {
            self.kept_alert = Some(alert.labels.clone());
        }
    }

    pub(crate) fn selected_metrics_row(&self) -> Option<devices::MetricsRow> {
        let device = self.selected_device()?;
        Some(devices::metrics_row(
            &self.names(),
            device,
            self.metrics.as_deref(),
            &self.found,
        ))
    }

    pub fn metrics_rows(&self) -> Vec<devices::MetricsRow> {
        let names = self.names();
        self.visible_metric_devices()
            .into_iter()
            .map(|index| {
                devices::metrics_row(
                    &names,
                    &self.devices[index],
                    self.metrics.as_deref(),
                    &self.found,
                )
            })
            .collect()
    }

    pub(crate) fn reporting(&self) -> usize {
        let names = self.names();
        self.metrics.as_deref().map_or(0, |samples| {
            self.devices
                .iter()
                .filter(|device| devices::any_series(&names, &device.name, samples))
                .count()
        })
    }

    pub(crate) fn metrics_listed(&self) -> bool {
        !self.devices.is_empty()
            && !matches!(
                self.reach(status::Service::Metrics),
                Reach::NotInLab | Reach::StackDown
            )
    }

    pub(crate) fn visible_metric_devices(&self) -> Vec<usize> {
        if !self.metrics_listed() {
            return Vec::new();
        }
        self.devices_matching(&self.metrics_filter)
    }

    pub(crate) fn marked_metrics_row(&self) -> Option<usize> {
        kept_row(&self.visible_metric_devices(), |&index| {
            Some(&self.devices[index].name) == self.kept_device.as_ref()
        })
    }

    pub(crate) fn marked_metrics_device(&self) -> Option<usize> {
        Some(self.visible_metric_devices()[self.marked_metrics_row()?])
    }

    fn keep_marked_device(&mut self) {
        if self.workbench != Workbench::Observability {
            return;
        }
        if let Some(index) = self.marked_metrics_device() {
            self.kept_device = Some(self.devices[index].name.clone());
        }
    }

    pub fn alert_device(&self, alert: &Alert) -> Option<usize> {
        self.device_index(devices::alert_device(&self.names(), alert)?)
    }

    pub(crate) fn device_index(&self, name: &str) -> Option<usize> {
        self.devices.iter().position(|device| device.name == name)
    }

    pub fn lab_logs(&self) -> ShownLabLogs<'_> {
        let rows = self
            .lab_logs
            .shown()
            .into_iter()
            .map(|held| {
                (
                    held.line.nanoseconds,
                    held.device.as_str(),
                    held.shown.as_str(),
                )
            })
            .collect();
        (
            rows,
            self.lab_logs.following,
            self.marked_lab_row(),
            self.lab_logs
                .filter
                .set()
                .map(|_| self.lab_logs.lines.len()),
        )
    }

    pub(crate) fn log_lines_shown(&self) -> bool {
        self.reach(status::Service::Logs) == Reach::Answers
    }

    fn marked_lab_row(&self) -> Option<usize> {
        if self.lab_logs.following {
            return None;
        }
        kept_row(&self.lab_logs.shown(), |held| {
            self.lab_mark
                .as_ref()
                .is_some_and(|(device, line)| held.device == *device && held.line == *line)
        })
    }

    fn marked_lab_line(&self) -> Option<&DeviceLine> {
        self.lab_logs.shown().get(self.marked_lab_row()?).copied()
    }

    fn keep_mark(&mut self) {
        if self.lab_logs.following {
            self.lab_mark = None;
        } else if let Some(held) = self.marked_lab_line() {
            self.lab_mark = Some((held.device.clone(), held.line.clone()));
        }
    }

    pub(crate) fn lab_can_pause(&self) -> bool {
        self.asking().contains(&status::Service::Logs)
            && (!self.lab_logs.following || !self.lab_logs.lines.is_empty())
    }

    pub(crate) fn lab_can_filter(&self) -> bool {
        self.log_lines_shown() && !self.lab_logs.lines.is_empty()
    }

    pub(crate) fn lab_can_move(&self) -> bool {
        self.log_lines_shown() && self.lab_logs.shown().len() > 1
    }

    pub(crate) fn alerts_can_step(&self) -> bool {
        self.visible_alerts().len() > 1
    }

    pub(crate) fn alerts_listed(&self) -> bool {
        !self.shown_alerts().is_empty()
    }

    pub(crate) fn alert_opens(&self) -> Option<usize> {
        self.selected_alert()
            .and_then(|alert| self.alert_device(alert))
    }

    pub(crate) fn metrics_can_step(&self) -> bool {
        self.visible_metric_devices().len() > 1
    }

    pub(crate) fn help_can_scroll(&self) -> bool {
        self.help_all && self.help_overflow > 0
    }

    pub(crate) fn lab_pane_can_step(&self) -> bool {
        match self.focus {
            Focus::Lines => self.lab_overflow > 0,
            Focus::Tabs => self.nodes.len() > 1,
            Focus::List | Focus::Run => self.chapters().iter().any(|index| *index != self.chapter),
        }
    }

    pub(crate) fn service_tabs(&self) -> &'static [Tab] {
        let stack = self.stacks.get(self.selected);
        let docker = stack.is_some_and(|stack| watched(stack) && !external(stack));
        let simulator = stack.is_some_and(|stack| !watched(stack))
            || self
                .services
                .get(self.service)
                .is_some_and(|service| service.name == status::row(status::Service::Sonda).compose);
        let shell = self.services.get(self.service).is_some_and(|service| {
            self.session_of(&service_session(&service.name))
                .is_some_and(|session| session.state.marked())
        });
        match (docker, simulator) {
            (true, true) if shell => &SIMULATOR_SHELL_TABS,
            (true, false) if shell => &CONTAINER_SHELL_TABS,
            (true, true) => &SIMULATOR_TABS,
            (true, false) => &CONTAINER_TABS,
            (false, true) => &SONDA_ONLY_TABS,
            (false, false) => &EXTERNAL_TABS,
        }
    }

    pub(crate) fn services_list_tabs(&self) -> bool {
        self.tab_line_shown() && self.stack_drawn().is_some()
    }

    pub(crate) fn tab_line_shown(&self) -> bool {
        self.workbench != Workbench::Services
            || self.stacks.is_empty()
            || (0..self.stacks.len())
                .any(|index| self.in_open_folder(index) && self.states[index].total() != Some(0))
    }

    pub(crate) fn stack_drawn(&self) -> Option<usize> {
        (self.selected < self.stacks.len()).then_some(self.selected)
    }

    fn stack_actions_reach(&self) -> bool {
        self.focus == Focus::List || matches!(self.tab, Tab::Overview | Tab::Logs)
    }

    fn device_drawn(&self) -> bool {
        (self.workbench, self.focus) != (Workbench::Devices, Focus::List)
            || self.visible_devices().contains(&self.device)
    }

    pub(crate) fn can_open_logs(&self) -> bool {
        self.stack_drawn().is_some()
            && !self.services.is_empty()
            && self.service_tabs().contains(&Tab::Logs)
    }

    pub(crate) fn services_can_step(&self) -> bool {
        self.services.len() > 1
    }

    pub(crate) fn logs_open(&self) -> bool {
        self.logs.is_some()
    }

    pub(crate) fn logs_following(&self) -> bool {
        self.logs.as_ref().is_some_and(|logs| logs.following)
    }

    pub(crate) fn logs_can_pause(&self) -> bool {
        self.logs
            .as_ref()
            .is_some_and(|logs| !logs.following || !logs.lines.is_empty())
    }

    pub(crate) fn logs_can_scroll(&self) -> bool {
        self.logs.as_ref().is_some_and(|logs| logs.shown() > 1)
    }

    pub(crate) fn run_can_scroll(&self) -> bool {
        self.run_overflow() > 0
    }

    pub(crate) fn run_can_follow(&self) -> bool {
        self.run_scroll() < self.run_overflow()
    }

    pub(crate) fn devices_can_step(&self) -> bool {
        let cursor = self.drawn_cursor();
        let devices = self.visible_devices().into_iter().map(Cursor::Device);
        let alerts = (0..self.shown_alerts().len()).map(Cursor::Alert);
        devices.chain(alerts).any(|row| Some(row) != cursor)
    }

    pub(crate) fn drawn_cursor(&self) -> Option<Cursor> {
        let drawn = match self.cursor {
            Cursor::Device(at) => self.visible_devices().contains(&at),
            Cursor::Alert(at) => at < self.shown_alerts().len(),
        };
        drawn.then_some(self.cursor)
    }

    pub(crate) fn cursor_opens(&self) -> Option<(usize, Tab)> {
        self.row_opens(self.drawn_cursor()?)
    }

    pub(crate) fn row_opens(&self, row: Cursor) -> Option<(usize, Tab)> {
        match row {
            Cursor::Device(index) => Some((index, self.tab)),
            Cursor::Alert(at) => self
                .alert_device(&self.shown_alerts()[at])
                .map(|index| (index, Tab::Timeline)),
        }
    }

    pub(crate) fn can_type_in_terminal(&self) -> bool {
        if self.workbench == Workbench::Services {
            let shell = ACTIONS.iter().find(|action| action.words() == EXEC);
            return self.service_actions_reach()
                && shell.is_some_and(|shell| self.blocked(shell).is_none());
        }
        let Some(target) = self.action_target(SHELL.row) else {
            return false;
        };
        let Target::Device(device) = &target else {
            return false;
        };
        let resumes = self.session_of(device).is_some_and(|session| {
            matches!(
                session.state,
                terminal::State::Connecting { .. } | terminal::State::Connected { .. }
            )
        });
        resumes || pieces(&SHELL, &target, self).is_some()
    }

    pub(crate) fn in_session(&self) -> bool {
        self.sessions.typed().is_some()
    }

    pub(crate) fn overview_can_scroll(&self) -> bool {
        self.overview_overflow > 0
    }

    pub(crate) fn interfaces_can_step(&self) -> bool {
        self.interfaces().len() > 1
    }

    pub(crate) fn timeline_can_step(&self) -> bool {
        self.timeline().len() > 1
    }

    pub(crate) fn timeline_opens(&self) -> bool {
        !self.timeline().is_empty()
    }

    pub(crate) fn popup_can_scroll(&self) -> bool {
        self.popup.is_some() && self.popup_overflow > 0
    }

    pub(crate) fn device_logs_following(&self) -> bool {
        self.device_logs.following
    }

    pub(crate) fn device_logs_can_pause(&self) -> bool {
        !self.device_logs.following || !self.device_logs.lines.is_empty()
    }

    pub(crate) fn device_logs_can_scroll(&self) -> bool {
        self.device_logs.shown().len() > 1
    }

    fn config_rows(&self) -> (usize, Option<Vec<usize>>) {
        match self.intended_view() {
            Some(view) => (
                view.rows.len(),
                Some(
                    (0..view.rows.len())
                        .filter(|row| view.rows[*row].0 == '+')
                        .collect(),
                ),
            ),
            None => (
                self.config().map_or(0, |(_, _, shown, _)| shown.len()),
                None,
            ),
        }
    }

    pub(crate) fn config_moves(&self) -> (Option<bool>, bool) {
        let (shown, differences) = self.config_rows();
        let jumps = differences.map(|rows| rows.iter().any(|row| *row != self.config_scroll));
        (jumps, shown > 1)
    }

    pub(crate) fn lab_enter_device(&self) -> Option<usize> {
        if !self.log_lines_shown() {
            return None;
        }
        self.device_index(&self.marked_lab_line()?.device)
    }

    pub fn interfaces(&self) -> Vec<devices::Row> {
        self.selected_device().map_or_else(Vec::new, |device| {
            devices::join(
                &self.names(),
                &device.name,
                &device.interfaces,
                &device.sessions,
                self.metrics.as_deref(),
            )
        })
    }

    pub fn session_states(&self) -> Vec<(Session, String)> {
        let Some(device) = self.selected_device() else {
            return Vec::new();
        };
        devices::session_states(&self.names(), device, self.metrics.as_deref())
    }

    pub fn timeline(&self) -> Vec<devices::Entry> {
        let Some(device) = self.selected_device() else {
            return Vec::new();
        };
        let answers = |service| self.reach(service) == Reach::Answers;
        let (rcas, logs): (&[Line], Vec<(i64, &str)>) = if answers(status::Service::Logs) {
            (&self.rcas, self.held_device_logs().collect())
        } else {
            (&[], Vec::new())
        };
        let names = self.names();
        let alerts: Vec<&Alert> = if answers(status::Service::Alerts) {
            self.alerts
                .iter()
                .filter(|alert| devices::alert_device(&names, alert) == Some(device.name.as_str()))
                .collect()
        } else {
            Vec::new()
        };
        devices::merge(
            &device.name,
            &alerts,
            if answers(status::Service::Flows) {
                &self.runs
            } else {
                &[]
            },
            rcas,
            &logs,
            Duration::from_secs(self.window * 60),
            self.wall,
        )
    }

    pub fn timeline_row(&self) -> usize {
        self.timeline_row
            .min(self.timeline().len().saturating_sub(1))
    }

    pub(crate) fn interface_row(&self) -> usize {
        self.interface_row
            .min(self.interfaces().len().saturating_sub(1))
    }

    pub fn popup(&self) -> bool {
        self.popup.is_some()
    }

    pub(crate) fn popup_entry(&self) -> Option<&devices::Entry> {
        self.popup.as_ref().map(|(_, entry)| entry)
    }

    fn keep_entry(&mut self) {
        let drawn = Place::of(self) == Place::TimelineEntry;
        if self
            .popup
            .as_ref()
            .is_some_and(|(device, _)| !drawn || !self.is_selected(device))
        {
            self.popup = None;
        }
    }

    pub fn device_logs(&self) -> Option<ShownDeviceLogs<'_>> {
        let device = self.selected_device()?;
        Some((
            device.name.as_str(),
            self.shown_device_logs(),
            self.device_logs.following,
            self.logs_scroll,
        ))
    }

    fn held_device_logs(&self) -> impl Iterator<Item = (i64, &str)> {
        self.device_logs
            .lines
            .iter()
            .map(|held| (held.line.nanoseconds, held.shown.as_str()))
    }

    fn shown_device_logs(&self) -> Vec<(i64, &str)> {
        self.device_logs
            .shown()
            .into_iter()
            .map(|held| (held.line.nanoseconds, held.shown.as_str()))
            .collect()
    }

    pub fn window(&self) -> u64 {
        self.window
    }

    pub fn environment(&self) -> Option<&Environment> {
        self.environment
            .as_ref()
            .or_else(|| self.selected_environment())
    }

    pub(crate) fn selected_environment(&self) -> Option<&Environment> {
        self.stacks
            .get(self.selected)
            .and_then(|stack| stack.environment.as_ref())
    }

    pub fn names(&self) -> Names {
        self.environment()
            .map(|environment| environment.observability.names.clone())
            .unwrap_or_default()
    }

    pub(crate) fn sot_backend(&self) -> Option<&Backend> {
        let chosen = self
            .environment()
            .map(|environment| &environment.sot.backend);
        self.backend.as_ref().or(chosen)
    }

    pub fn sot(&self) -> String {
        match self.sot_backend() {
            Some(Backend::Infrahub { .. }) => "infrahub".to_string(),
            Some(Backend::File { .. }) => "file".to_string(),
            Some(Backend::NoFile) => "none".to_string(),
            None => {
                let infrahub = self
                    .stacks
                    .get(self.selected)
                    .and_then(|stack| {
                        env_value(&stack.env, status::row(status::Service::Sot).setting?)
                    })
                    .is_some();
                if infrahub { "infrahub" } else { "none" }.to_string()
            }
        }
    }

    pub fn place(&self) -> (&'static str, String) {
        if self.in_first_chooser() {
            let label = match held(&self.stacks) {
                Held::Readable | Held::OnlyRefused => "no environment open",
                Held::NoEnvironment => "no environment here",
            };
            return (label, String::new());
        }
        let stack = self.stacks.get(self.selected);
        let (name, kind) = match (&self.lab, stack) {
            (Some(lab), _) => located_name(lab),
            (None, Some(stack)) if stack.kind != StackKind::Sonda => {
                (stack.name.clone(), kind_text(stack.kind))
            }
            (None, _) => return ("sonda only", status::without_login(self.sonda.server())),
        };
        (kind, name)
    }

    pub fn quit(&self) -> bool {
        self.quit
    }

    pub(crate) fn picked(&self) -> bool {
        matches!(self.pick, Some(Pick::Ready(_))) && self.question.is_none()
    }

    pub fn take_pick(&mut self) -> Option<usize> {
        match self.pick {
            Some(Pick::Ready(index)) if self.picked() => {
                self.pick = None;
                Some(index)
            }
            _ => None,
        }
    }

    pub fn ask_to_open(&mut self, index: usize) -> bool {
        let (sessions, action) = self.live();
        if sessions.is_empty() && !action {
            return false;
        }
        self.question = Some(Question::Open {
            index,
            name: self.stacks[index].name.clone(),
            sessions,
            action,
        });
        true
    }

    fn live(&self) -> (Vec<String>, bool) {
        let sessions = self
            .sessions
            .live()
            .map(|session| session.device.clone())
            .collect();
        (sessions, self.active().is_some())
    }

    pub(crate) fn not_opened(&mut self, index: usize, reason: &str) {
        self.notice = Some(self.not_opened_text(index, reason));
    }

    fn not_opened_text(&self, index: usize, reason: &str) -> String {
        format!("{} not opened: {reason}", self.stacks[index].name)
    }

    pub fn exit_code(&self) -> i32 {
        self.exit_code
    }

    pub fn run(&self) -> Option<&Run> {
        self.run.as_ref()
    }

    pub fn question(&self) -> Option<&Question> {
        self.question.as_ref()
    }

    pub(crate) fn open_question(&self) -> Option<(String, Option<&str>)> {
        if let Some(question) = &self.question {
            return Some((question.text(), question.command()));
        }
        let text = self.sonda.question().filter(|_| self.prompting())?;
        Some((text, None))
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn untested(&self) -> &[String] {
        &self.untested
    }

    pub fn version(&self, service: status::Service) -> Option<&str> {
        self.versions
            .iter()
            .find(|(known, _)| *known == service)
            .map(|(_, version)| version.as_str())
    }

    pub fn failed(&self, target: &Target) -> bool {
        self.failed.contains(target)
    }

    pub fn chapters(&self) -> Vec<usize> {
        (0..self.stacks.len())
            .filter(|index| self.stacks[*index].kind == StackKind::BookLab)
            .filter(|index| self.in_open_folder(*index))
            .collect()
    }

    pub fn selected_chapter(&self) -> Option<usize> {
        self.chapters()
            .contains(&self.chapter)
            .then_some(self.chapter)
    }

    pub fn nodes(&self) -> &[book::NodeRow] {
        &self.nodes
    }

    pub fn nodes_ok(&self) -> bool {
        self.nodes_ok
    }

    pub(crate) fn node_row(&self) -> usize {
        self.node_row
    }

    pub(crate) fn located(&self) -> Option<&Located> {
        self.lab.as_ref()
    }

    pub(crate) fn lab_name(&self) -> Option<String> {
        self.lab.as_ref().map(|lab| located_name(lab).0)
    }

    pub fn nodes_from(&self) -> Option<Nodes> {
        self.nodes_from
    }

    pub(crate) fn topology(&self) -> Option<&Path> {
        self.topology.as_deref()
    }

    pub(crate) fn has_chapters_box(&self) -> bool {
        self.nodes_from == Some(Nodes::Chapters)
    }

    pub fn files(&self) -> Option<&Rendered> {
        self.files.as_ref()
    }

    pub fn workbenches(&self) -> Vec<Workbench> {
        WORKBENCHES
            .into_iter()
            .filter(|&workbench| workbench != Workbench::Lab || self.nodes_from.is_some())
            .collect()
    }

    pub fn lab_with_nodes(&self) -> bool {
        matches!(
            self.lab.as_ref().map(|lab| &lab.kind),
            Some(Kind::BookLab(_) | Kind::LabcliLab)
        )
    }

    pub(crate) fn device_tabs(&self) -> &'static [Tab] {
        if self.lab_with_nodes() {
            &LAB_DEVICE_TABS
        } else {
            &DEVICE_TABS
        }
    }

    pub fn config(&self) -> Option<(&str, Option<&Config>, Vec<&str>, usize)> {
        let device = self.selected_device()?;
        let kept = self.configs.get(&device.name);
        let shown = kept.map_or_else(Vec::new, |kept| {
            kept.lines
                .iter()
                .map(String::as_str)
                .filter(|line| self.config_filter.matches(line))
                .collect()
        });
        Some((device.name.as_str(), kept, shown, self.config_scroll))
    }

    fn selected_intended(&self) -> Option<&Intended> {
        self.intended.get(&self.selected_device()?.name)
    }

    pub(crate) fn has_template(&self) -> bool {
        self.selected_intended()
            .is_some_and(|intended| !matches!(intended.text, Err(Failure::NoTemplate(_))))
    }

    pub(crate) fn no_template(&self) -> Option<&str> {
        match &self.selected_intended()?.text {
            Err(Failure::NoTemplate(words)) => Some(words),
            _ => None,
        }
    }

    pub fn intended_view(&self) -> Option<IntendedView<'_>> {
        if self.config_view == ConfigView::Running || !self.has_template() {
            return None;
        }
        let device = self.selected_device()?;
        let intended = self.intended.get(&device.name)?;
        if let Err(failure) = &intended.text {
            return Some(IntendedView {
                since: &intended.since,
                lines: 0,
                fetched: None,
                missing: None,
                rows: Vec::new(),
                scroll: self.config_scroll,
                error: Some(failure.to_string()),
            });
        }
        let (checked, kept) = self.comparison(&device.name)?;
        let rows = checked
            .iter()
            .filter(|checked| self.config_filter.matches(checked.line))
            .flat_map(|checked| {
                let lacking = checked.lacking.as_ref().filter(|_| kept.is_some());
                let mark = if lacking.is_some() { '+' } else { ' ' };
                std::iter::once((mark, checked.line))
                    .chain(lacking.into_iter().flatten().map(|hint| ('-', *hint)))
            })
            .collect();
        Some(IntendedView {
            since: &intended.since,
            lines: checked.len(),
            fetched: kept.map(|kept| kept.fetched.as_str()),
            missing: kept.map(|_| missing(&checked)),
            rows,
            scroll: self.config_scroll,
            error: None,
        })
    }

    pub(crate) fn has_driver(&self, name: &str) -> bool {
        self.driver(name).is_some()
    }

    fn driver(&self, name: &str) -> Option<device::Driver> {
        let node = self.nodes.iter().find(|node| node.name == name)?;
        device::driver(&node.kind).ok()
    }

    pub(crate) fn intended_text(&self, device: &str) -> Option<&str> {
        self.intended.get(device)?.text.as_deref().ok()
    }

    fn comparison(&self, device: &str) -> Option<(Vec<Checked<'_>>, Option<&Config>)> {
        let intended = self.intended.get(device)?;
        let text = intended.text.as_deref().ok()?;
        let kept = self.configs.get(device);
        Some((
            compare(
                text,
                kept.map_or(&[][..], |kept| &kept.lines),
                intended.syntax,
            ),
            kept,
        ))
    }

    pub fn agreement(&self, device: &str) -> Agreement {
        if self.fetch_errors.contains_key(device) {
            return Agreement::Failed;
        }
        match self.comparison(device) {
            Some((checked, Some(_))) => match missing(&checked) {
                0 => Agreement::InSync,
                count => Agreement::Missing(count),
            },
            _ => Agreement::Unknown,
        }
    }

    pub fn fetch_error(&self, device: &str) -> Option<&str> {
        self.fetch_errors.get(device).map(String::as_str)
    }

    #[cfg(test)]
    pub(crate) fn config_of(&self, device: &str) -> Option<&Config> {
        self.configs.get(device)
    }

    fn types_q(&self) -> bool {
        !self.too_small() && (self.typing() || self.prompting())
    }

    fn prompting(&self) -> bool {
        self.workbench == Workbench::Services
            && self.focus != Focus::List
            && self.tab == Tab::Sonda
            && self.sonda.prompt() != &Prompt::None
    }

    fn has_lines(&self) -> bool {
        self.workbench == Workbench::Lab
            || (self.workbench == Workbench::Services && self.tab == Tab::Sonda)
    }

    fn settle_focus(&mut self) {
        if self.focus == Focus::Lines && !self.has_lines() {
            self.focus = Focus::Tabs;
        }
    }

    fn apply_services(
        &mut self,
        index: usize,
        defined: Result<Vec<String>, String>,
        listed: Result<Vec<lab::Service>, String>,
    ) {
        let Some(name) = self.stacks.get(index).map(|stack| stack.name.clone()) else {
            return;
        };
        let listed = self.answered(index, &format!("ps {name}"), listed);
        let defined = self.answered(index, &format!("config {name}"), defined);
        self.defined[index] = defined.clone();
        self.states[index] = match (&defined, &listed) {
            (Some(defined), Some(listed)) => StackState::of(defined, listed),
            _ => StackState::Failed,
        };
        let Some(rows) = listed.filter(|_| index == self.selected) else {
            return;
        };
        let without_row: Vec<String> = defined
            .unwrap_or_default()
            .into_iter()
            .filter(|name| rows.iter().all(|row| row.name != *name))
            .collect();
        let mut services: Vec<Service> = rows
            .into_iter()
            .map(|row| Service {
                health: health_of(&self.health, &row.name, &row.state),
                name: row.name,
                state: row.state,
                port: row.port,
                age: row.age,
                container_health: Some(row.health).filter(|health| !health.is_empty()),
                exit_code: row.exit_code,
                image: row.image,
                status: row.status,
                publishers: row.publishers,
            })
            .collect();
        services.extend(without_row.into_iter().map(|name| Service {
            health: health_of(&self.health, &name, "—"),
            name,
            state: "—".to_string(),
            port: None,
            age: None,
            container_health: None,
            exit_code: None,
            image: None,
            status: None,
            publishers: Vec::new(),
        }));
        self.services = services;
        self.service = self.service.min(self.services.len().saturating_sub(1));
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        self.sonda = data::Model::new(self.sonda_address(index));
        self.services.clear();
        self.health.clear();
        self.service = 0;
        self.logs = None;
        self.depends = None;
        self.depends_asked = false;
        self.lab_logs.clear();
        self.lab_mark = None;
        if self.tab == Tab::Logs && self.workbench == Workbench::Services {
            self.tab = Tab::Overview;
        }
    }

    pub(crate) fn open_chapter(&mut self, picked: &Stack) {
        let same = |index: &usize| {
            let row = &self.stacks[*index];
            (&row.path, row.kind, &row.name) == (&picked.path, picked.kind, &picked.name)
        };
        if let Some(index) = self.chapters().into_iter().find(same) {
            self.chapter = index;
            self.select(index);
        }
    }

    fn open_chooser(&mut self) {
        self.chooser = true;
        self.chooser_row = Some(self.stack_drawn().unwrap_or(0));
    }

    fn close_chooser(&mut self) {
        self.chooser = false;
        self.chooser_row = None;
        self.pick = None;
    }

    fn open_help(&mut self) {
        self.help = true;
        self.help_all = false;
        self.help_scroll = 0;
    }

    fn chooser_key(&mut self, code: KeyCode) -> Answer {
        let row = self.chooser_row.as_mut().unwrap_or(&mut self.selected);
        match code {
            KeyCode::Char('j') | KeyCode::Down => {
                moved((*row + 1).min(self.stacks.len().saturating_sub(1)), row)
            }
            KeyCode::Char('k') | KeyCode::Up => moved(row.saturating_sub(1), row),
            KeyCode::Char('a' | ' ') => moved(Some(0), &mut self.menu),
            KeyCode::Char('x') => self.dismiss_error(),
            KeyCode::Char('?') => {
                self.open_help();
                Answer::Did(Vec::new())
            }
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => {
                if !self.chooser_reopened() {
                    return Answer::Idle;
                }
                self.close_chooser();
                Answer::Did(Vec::new())
            }
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                let index = self.selected_stack();
                let Some(stack) = self.stacks.get(index) else {
                    return Answer::Idle;
                };
                if let Some(reason) = &stack.refused {
                    let reason = format!("{}: {reason}", stack.path.join(FILE).display());
                    return Answer::Said(self.not_opened_text(index, &reason));
                }
                let open = index == self.selected;
                if !self.chooser_reopened() || !self.in_open_folder(index) {
                    self.pick = Some(Pick::Ready(index));
                    return Answer::Did(Vec::new());
                }
                self.close_chooser();
                if open {
                    return Answer::Did(Vec::new());
                }
                self.select(index);
                if self.workbench == Workbench::Services {
                    self.tab = Tab::Overview;
                }
                Answer::Did(vec![Command::SelectStack(index)])
            }
            _ => Answer::Idle,
        }
    }

    fn workbench_key(&mut self, key: KeyEvent) -> Answer {
        if self.flap.is_some() {
            return self.flap_key(key.code);
        }
        if let Some(mut asked) = self.asked.take() {
            let typed = asked.text.type_key(key.code);
            if asked.text.typing {
                self.asked = Some(asked);
                return typed;
            }
            let Some(text) = asked.text.text.take() else {
                return typed;
            };
            let name = match asked.step {
                Step::Command => {
                    asked.args.push(vec![OsString::from(&text)]);
                    let allowed = match asked.then {
                        Then::Act(action) => allowed(action, self),
                        Then::Terminal(allowed) | Then::Run(_, allowed) => Ok(allowed),
                    };
                    let allowed = match allowed {
                        Ok(allowed) => allowed,
                        Err(text) => return Answer::Said(text),
                    };
                    let asking = match asked.then {
                        Then::Act(action) if verdict(action, self) == Verdict::Ask => Some(action),
                        _ => None,
                    };
                    if let Some(action) = asking {
                        self.question = Some(Question::Pending {
                            text: format!("{} y/n", question(action, &asked.target, self, &text)),
                            command: shown_command(&asked.args),
                            args: asked.args,
                            target: asked.target,
                            login: Some(asked.typed),
                            hands_back: HandsBack::Nothing,
                            allowed,
                        });
                        return Answer::Did(Vec::new());
                    }
                    return Answer::Did(self.start_run(
                        allowed,
                        asked.args,
                        asked.target,
                        HandsBack::Nothing,
                        asked.typed,
                    ));
                }
                Step::User { .. } => device::USER,
                Step::Password { .. } => device::PASSWORD,
            };
            let Some(value) = device::credential(name, Some(text), &EnvPairs::default()) else {
                return typed;
            };
            if name == device::USER {
                asked.typed.user = Some(value);
            } else {
                asked.typed.password = Some(Password::new(value));
            }
            let commands = self.login_then(asked.then, asked.args, asked.target, asked.typed);
            return self.came_of(commands);
        }
        if self.device_filter.typing {
            let typed = self.device_filter.type_key(key.code);
            return typed.and(Answer::sent(self.show_cursor()));
        }
        if self.device_logs.filter.typing {
            return self.device_logs.filter.type_key(key.code);
        }
        if self.lab_logs.filter.typing {
            return self.lab_logs.filter.type_key(key.code);
        }
        if self.config_filter.typing {
            return self.config_filter.type_key(key.code);
        }
        if self.alert_filter.typing {
            return self.alert_filter.type_key(key.code);
        }
        if self.metrics_filter.typing {
            return self.metrics_filter.type_key(key.code);
        }
        if let Some(logs) = self.logs.as_mut().filter(|logs| logs.filter.typing) {
            return logs.filter.type_key(key.code);
        }
        let sonda_keys = self.sonda_place();
        if self.prompting() && (key.code != KeyCode::Esc || self.sonda.question().is_some()) {
            return self.sonda_key(key);
        }
        if self.focus != Focus::Run {
            if let Some(answer) = self.action_key(key.code) {
                return answer;
            }
        } else if let KeyCode::Char(typed) = key.code {
            if let Some(notice) = self.run_pane_notice(typed) {
                return Answer::Said(notice);
            }
        }
        if let Some(place) = workbench_place(key.code) {
            return match self.workbenches().get(place) {
                Some(&workbench) => self.switch(workbench),
                None => Answer::Idle,
            };
        }
        match key.code {
            KeyCode::Char('?') => {
                self.open_help();
                Answer::Did(Vec::new())
            }
            KeyCode::Char('e') => {
                self.open_chooser();
                Answer::Did(Vec::new())
            }
            KeyCode::Char('x') => self.dismiss_error(),
            KeyCode::Char('a') => moved(Some(0), &mut self.menu),
            KeyCode::Char(' ') if self.focus != Focus::Run => moved(Some(0), &mut self.menu),
            KeyCode::Char('o') if self.focus == Focus::Run => {
                self.fold_pane();
                Answer::Did(Vec::new())
            }
            KeyCode::Char('o') => {
                self.run_pane = true;
                self.focus = Focus::Run;
                Answer::Did(Vec::new())
            }
            KeyCode::Tab => self.next_tab(true),
            KeyCode::BackTab => self.next_tab(false),
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => self.escape(),
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => self.go_in(),
            KeyCode::Char('r') if !sonda_keys => Answer::Did(vec![Command::Refresh]),
            KeyCode::Char('j' | 'k' | 'f') | KeyCode::Up | KeyCode::Down
                if self.focus == Focus::Run =>
            {
                self.run_key(key.code)
            }
            KeyCode::Char(typed)
                if typed == SHELL.key
                    && self.workbench == Workbench::Devices
                    && self.focus != Focus::Run =>
            {
                self.type_in_terminal()
            }
            _ => self.place_key(key),
        }
    }

    fn place_key(&mut self, key: KeyEvent) -> Answer {
        match self.workbench {
            _ if self.focus == Focus::Run => Answer::Idle,
            Workbench::Services => self.services_key(key),
            Workbench::Devices => self.devices_key(key),
            Workbench::Lab => self.lab_key(key.code),
            Workbench::Observability => self.observability_key(key.code),
        }
    }

    fn go_in(&mut self) -> Answer {
        if self.workbench == Workbench::Lab {
            return match self.lab_pane_beside(true) {
                Some(next) if self.focus != Focus::Tabs => moved(next, &mut self.focus),
                _ => Answer::Idle,
            };
        }
        self.place_key(KeyEvent::from(KeyCode::Enter))
    }

    fn next_tab(&mut self, forward: bool) -> Answer {
        let panes = self.lab_panes();
        match self.workbench {
            Workbench::Lab if self.focus == Focus::Run => {
                let next = if forward {
                    panes[0]
                } else {
                    panes[panes.len() - 1]
                };
                moved(next, &mut self.focus)
            }
            Workbench::Lab => moved(step(&panes, self.focus, forward), &mut self.focus),
            Workbench::Devices if self.focus == Focus::List => {
                let answer = self.open_device_tab(forward);
                if self.terminal_shown() {
                    self.focus = Focus::Tabs;
                }
                answer
            }
            Workbench::Services if self.focus == Focus::List => {
                if !self.services_list_tabs() {
                    return Answer::Idle;
                }
                let before = self.tab;
                let next = step(self.service_tabs(), before, forward);
                if next == Tab::Terminal {
                    self.kept_tab = before;
                }
                self.tab = next;
                self.focus = if self.terminal_shown() {
                    Focus::Tabs
                } else {
                    Focus::List
                };
                Answer::changed(next != before)
            }
            _ => {
                let bracket = if forward { ']' } else { '[' };
                self.place_key(KeyEvent::from(KeyCode::Char(bracket)))
            }
        }
    }

    fn lab_panes(&self) -> Vec<Focus> {
        if self.has_chapters_box() {
            vec![Focus::List, Focus::Tabs, Focus::Lines]
        } else {
            vec![Focus::Tabs, Focus::Lines]
        }
    }

    fn lab_pane_beside(&self, inward: bool) -> Option<Focus> {
        let panes = self.lab_panes();
        let at = panes.iter().position(|pane| *pane == self.focus)?;
        neighbour(&panes, at, inward)
    }

    fn switch(&mut self, workbench: Workbench) -> Answer {
        let before = (self.workbench, self.focus, self.tab);
        let left_devices = self.workbench == Workbench::Devices && workbench != Workbench::Devices;
        self.workbench = workbench;
        if matches!(workbench, Workbench::Lab | Workbench::Observability) {
            self.focus = self.first_focus();
        }
        let tabs: &[Tab] = match workbench {
            Workbench::Devices => self.device_tabs(),
            Workbench::Services => self.service_tabs(),
            Workbench::Lab | Workbench::Observability => &[],
        };
        if !tabs.is_empty() && !tabs.contains(&self.tab) {
            self.tab = tabs[0];
        }
        self.settle_focus();
        if left_devices {
            return Answer::Did(vec![Command::OpenTab(Tab::Overview)]);
        }
        match (workbench, self.selected_device()) {
            (Workbench::Devices, Some(device)) => Answer::Did(vec![
                Command::SelectDevice(device.name.clone()),
                Command::OpenTab(self.tab),
            ]),
            _ => Answer::changed((self.workbench, self.focus, self.tab) != before),
        }
    }

    pub(crate) fn can_go_out(&self) -> bool {
        !self.chooser && self.way_out().is_some()
    }

    fn way_out(&self) -> Option<Out> {
        let services = self.workbench == Workbench::Services;
        let out = match self.workbench {
            Workbench::Lab => self
                .lab_pane_beside(false)
                .unwrap_or_else(|| self.first_focus()),
            _ => self.first_focus(),
        };
        if self.workbench == Workbench::Devices && self.popup.is_some() {
            Some(Out::Popup)
        } else if self.run_pane() {
            Some(Out::Fold)
        } else if services && self.tab == Tab::Sonda && self.sonda.prompt() != &Prompt::None {
            Some(Out::Prompt)
        } else if services && self.tab == Tab::Logs {
            Some(Out::Logs)
        } else if services && self.focus == Focus::Lines {
            Some(Out::Focus(Focus::Tabs))
        } else {
            (out != self.focus).then_some(Out::Focus(out))
        }
    }

    pub(crate) fn lab_goes_in(&self) -> bool {
        self.workbench == Workbench::Lab
            && self.focus != Focus::Tabs
            && self.lab_pane_beside(true).is_some()
    }

    fn escape(&mut self) -> Answer {
        match self.way_out() {
            Some(Out::Fold) => self.fold_pane(),
            Some(Out::Prompt) => {
                return self.sonda_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            }
            Some(Out::Logs) => {
                self.tab = Tab::Overview;
                self.focus = Focus::List;
            }
            Some(Out::Popup) => self.popup = None,
            Some(Out::Focus(focus)) => self.focus = focus,
            None => return Answer::Idle,
        }
        Answer::Did(Vec::new())
    }

    fn fold_pane(&mut self) {
        self.run_pane = false;
        self.run_view.drawn = false;
        if self.focus == Focus::Run {
            self.focus = self.first_focus();
        }
    }

    fn run_key(&mut self, code: KeyCode) -> Answer {
        let follows = code == KeyCode::Char('f');
        let acts = if follows {
            self.run_can_follow()
        } else {
            self.run_can_scroll()
        };
        if !acts {
            return Answer::Idle;
        }
        let view = &mut self.run_view;
        let answer = if follows {
            moved(view.overflow, &mut view.scroll)
        } else {
            scroll_step(code, &mut view.scroll, view.overflow + 1)
        };
        view.following = view.scroll == view.overflow;
        answer
    }

    fn sonda_key(&mut self, key: KeyEvent) -> Answer {
        let denied = SONDA_ACTIONS
            .iter()
            .find(|action| KeyCode::Char(action.key) == key.code)
            .filter(|_| self.sonda.prompt() == &Prompt::None)
            .and_then(|action| self.denied(action));
        if let Some(text) = denied {
            return Answer::Said(text);
        }
        let asks = verdict(&SONDA_ACTIONS[0], self) == Verdict::Ask;
        self.sonda.ask_before_load(asks);
        let load = allowed(&SONDA_ACTIONS[0], self);
        let delete = allowed(&SONDA_ACTIONS[1], self);
        let refused = match self.sonda.prompt() {
            Prompt::Path(_) | Prompt::Load(_) => load.clone().err(),
            Prompt::Delete(_) => delete.clone().err(),
            Prompt::None => None,
        };
        self.sonda.allow(load.ok(), delete.ok());
        let before = (self.sonda.selected_index(), self.sonda.prompt().clone());
        let commands: Vec<Command> = self
            .sonda
            .handle(key)
            .into_iter()
            .map(Command::Sonda)
            .collect();
        if commands.is_empty() && key.code != KeyCode::Esc && self.sonda.prompt() == &Prompt::None {
            if let Some(text) = refused {
                return Answer::Said(text);
            }
        }
        let after = (self.sonda.selected_index(), self.sonda.prompt().clone());
        Answer::changed(after != before).and(Answer::sent(commands))
    }

    fn services_key(&mut self, key: KeyEvent) -> Answer {
        if self.focus != Focus::List && self.tab_line_shown() {
            match key.code {
                KeyCode::Char('[') => {
                    return self.go_tab(step(self.service_tabs(), self.tab, false))
                }
                KeyCode::Char(']') => {
                    return self.go_tab(step(self.service_tabs(), self.tab, true))
                }
                _ => {}
            }
        }
        match (self.focus, self.tab) {
            (Focus::List, _) => self.list_key(key.code),
            (Focus::Lines, _) => self.details_key(key),
            (
                Focus::Tabs,
                Tab::Overview
                | Tab::Interfaces
                | Tab::Config
                | Tab::Timeline
                | Tab::Alerts
                | Tab::Metrics,
            ) => self.overview_key(key.code),
            (Focus::Tabs, Tab::Terminal) => self.terminal_key(key.code),
            (Focus::Tabs, Tab::Logs) => self.logs_key(key.code),
            (Focus::Tabs, Tab::Sonda) if key.code == KeyCode::Enter => {
                moved(Focus::Lines, &mut self.focus)
            }
            (Focus::Tabs, Tab::Sonda) => self.sonda_key(key),
            (Focus::Run, _) => Answer::Idle,
        }
    }

    fn details_key(&mut self, key: KeyEvent) -> Answer {
        let down = match key.code {
            KeyCode::Char('j') | KeyCode::Down => true,
            KeyCode::Char('k') | KeyCode::Up => false,
            _ => return self.sonda_key(key),
        };
        let before = self.sonda.details_scroll();
        if self.sonda.details_can_scroll() {
            self.sonda.move_details(down);
        }
        Answer::changed(self.sonda.details_scroll() != before)
    }

    fn devices_key(&mut self, key: KeyEvent) -> Answer {
        if self.focus == Focus::List {
            return self.device_list_key(key.code);
        }
        match key.code {
            KeyCode::Char('[') => return self.open_device_tab(false),
            KeyCode::Char(']') => return self.open_device_tab(true),
            _ => {}
        }
        match self.tab {
            Tab::Overview => self.device_overview_key(key.code),
            Tab::Interfaces => self.interfaces_key(key.code),
            Tab::Timeline => self.timeline_key(key.code),
            Tab::Logs => self.device_logs_key(key.code),
            Tab::Config => self.config_key(key.code),
            Tab::Terminal => self.terminal_key(key.code),
            _ => Answer::Idle,
        }
    }

    fn open_device_tab(&mut self, forward: bool) -> Answer {
        let next = step(self.device_tabs(), self.tab, forward);
        if next == Tab::Terminal {
            self.kept_tab = self.tab;
        }
        self.tab = next;
        let mut commands: Vec<Command> = self
            .selected_device()
            .map(|device| Command::SelectDevice(device.name.clone()))
            .into_iter()
            .collect();
        commands.push(Command::OpenTab(self.tab));
        Answer::Did(commands)
    }

    fn device_list_key(&mut self, code: KeyCode) -> Answer {
        match code {
            KeyCode::Char('j') | KeyCode::Down if self.devices_can_step() => self.step_cursor(true),
            KeyCode::Char('k') | KeyCode::Up if self.devices_can_step() => self.step_cursor(false),
            KeyCode::Char('/') => self.device_filter.start(),
            KeyCode::Enter => self.enter_cursor(),
            _ => Answer::Idle,
        }
    }

    fn step_cursor(&mut self, down: bool) -> Answer {
        let before = self.drawn_cursor();
        self.leave_hidden_alert();
        let visible = self.visible_devices();
        let next = match (self.drawn_cursor(), down) {
            (None, _) => visible
                .first()
                .map(|index| Cursor::Device(*index))
                .or_else(|| (!self.shown_alerts().is_empty()).then_some(Cursor::Alert(0))),
            (Some(Cursor::Device(at)), true) => visible
                .iter()
                .find(|index| **index > at)
                .map(|index| Cursor::Device(*index))
                .or_else(|| (!self.shown_alerts().is_empty()).then_some(Cursor::Alert(0))),
            (Some(Cursor::Device(at)), false) => visible
                .iter()
                .rev()
                .find(|index| **index < at)
                .map(|index| Cursor::Device(*index)),
            (Some(Cursor::Alert(at)), true) => {
                (at + 1 < self.shown_alerts().len()).then_some(Cursor::Alert(at + 1))
            }
            (Some(Cursor::Alert(0)), false) => visible.last().map(|index| Cursor::Device(*index)),
            (Some(Cursor::Alert(at)), false) => Some(Cursor::Alert(at - 1)),
        };
        match next {
            Some(Cursor::Device(index)) => return Answer::Did(self.go_device(index)),
            Some(alert) => self.cursor = alert,
            None => {}
        }
        Answer::changed(self.drawn_cursor() != before)
    }

    fn go_device(&mut self, index: usize) -> Vec<Command> {
        self.cursor = Cursor::Device(index);
        self.select_device(index)
    }

    fn leave_hidden_alert(&mut self) {
        if matches!(self.cursor, Cursor::Alert(at) if at >= self.shown_alerts().len()) {
            self.cursor = Cursor::Device(self.device);
        }
    }

    fn show_cursor(&mut self) -> Vec<Command> {
        self.leave_hidden_alert();
        let mut commands = Vec::new();
        let devices = self.visible_devices();
        if let (Cursor::Device(at), Some(&first)) = (self.cursor, devices.first()) {
            if !devices.contains(&at) {
                commands.extend(self.go_device(first));
            }
        }
        commands
    }

    fn enter_cursor(&mut self) -> Answer {
        match self.cursor_opens() {
            Some((index, tab)) => self.open_device_on(index, tab),
            None => Answer::Idle,
        }
    }

    fn open_device_on(&mut self, index: usize, tab: Tab) -> Answer {
        let mut commands = self.select_device(index);
        self.focus = Focus::Tabs;
        self.tab = tab;
        commands.push(Command::OpenTab(tab));
        Answer::Did(commands)
    }

    fn observability_key(&mut self, code: KeyCode) -> Answer {
        match code {
            KeyCode::Char('[') => {
                moved(step(&OBSERVABILITY_TABS, self.view, false), &mut self.view)
            }
            KeyCode::Char(']') => moved(step(&OBSERVABILITY_TABS, self.view, true), &mut self.view),
            KeyCode::Char('-') => self.change_window(false),
            KeyCode::Char('+') => self.change_window(true),
            _ if self.view == Tab::Logs => self.lab_logs_key(code),
            _ if self.view == Tab::Metrics => self.metrics_key(code),
            KeyCode::Char('j') | KeyCode::Down if self.alerts_can_step() => self.step_alert(true),
            KeyCode::Char('k') | KeyCode::Up if self.alerts_can_step() => self.step_alert(false),
            KeyCode::Char('/') if self.alerts_listed() => self.alert_filter.start(),
            KeyCode::Enter => self.open_in_devices(self.alert_opens(), Tab::Timeline),
            _ => Answer::Idle,
        }
    }

    fn lab_logs_key(&mut self, code: KeyCode) -> Answer {
        let following = self.lab_logs.following;
        if let Some(answer) = self.leave_newest(
            code,
            true,
            following,
            self.lab_can_move(),
            Model::lab_logs_key,
        ) {
            return answer;
        }
        match code {
            KeyCode::Char('f') if self.lab_can_pause() => {
                self.lab_logs.toggle();
                Answer::Did(Vec::new())
            }
            KeyCode::Char('/') if self.lab_can_filter() => self.lab_logs.filter.start(),
            KeyCode::Char('j') | KeyCode::Down if self.lab_can_move() => self.step_mark(true),
            KeyCode::Char('k') | KeyCode::Up if self.lab_can_move() => self.step_mark(false),
            KeyCode::Enter => self.open_in_devices(self.lab_enter_device(), Tab::Logs),
            _ => Answer::Idle,
        }
    }

    fn metrics_key(&mut self, code: KeyCode) -> Answer {
        let down = match code {
            KeyCode::Char('j') | KeyCode::Down if self.metrics_can_step() => true,
            KeyCode::Char('k') | KeyCode::Up if self.metrics_can_step() => false,
            KeyCode::Char('/') if self.metrics_listed() => return self.metrics_filter.start(),
            KeyCode::Enter => {
                return self.open_in_devices(self.marked_metrics_device(), Tab::Interfaces)
            }
            _ => return Answer::Idle,
        };
        let visible = self.visible_metric_devices();
        let before = self.marked_metrics_row();
        if let Some(index) = before.and_then(|at| neighbour(&visible, at, down)) {
            self.kept_device = Some(self.devices[index].name.clone());
        }
        Answer::changed(self.marked_metrics_row() != before)
    }

    fn step_mark(&mut self, down: bool) -> Answer {
        let before = self.marked_lab_row();
        let next = before.and_then(|at| neighbour(&self.lab_logs.shown(), at, down));
        if let Some(held) = next {
            self.lab_mark = Some((held.device.clone(), held.line.clone()));
        }
        Answer::changed(self.marked_lab_row() != before)
    }

    fn step_alert(&mut self, down: bool) -> Answer {
        let before = self.selected_alert_row();
        if let Some(index) = before.and_then(|at| neighbour(&self.visible_alerts(), at, down)) {
            self.kept_alert = Some(self.alerts[index].labels.clone());
        }
        Answer::changed(self.selected_alert_row() != before)
    }

    fn open_in_devices(&mut self, index: Option<usize>, tab: Tab) -> Answer {
        let Some(index) = index else {
            return Answer::Idle;
        };
        self.workbench = Workbench::Devices;
        self.device_filter = TypedText::default();
        self.cursor = Cursor::Device(index);
        self.open_device_on(index, tab)
    }

    fn select_device(&mut self, index: usize) -> Vec<Command> {
        let Some(name) = self.devices.get(index).map(|device| device.name.clone()) else {
            return Vec::new();
        };
        if index != self.device {
            self.device = index;
            self.device_logs.clear();
            self.rcas.clear();
            self.logs_scroll = 0;
            self.config_scroll = 0;
            self.timeline_row = 0;
            self.interface_row = 0;
            self.overview_scroll = 0;
        }
        vec![Command::SelectDevice(name)]
    }

    fn device_overview_key(&mut self, code: KeyCode) -> Answer {
        match code {
            KeyCode::Char('j') | KeyCode::Down if self.overview_can_scroll() => moved(
                (self.overview_scroll + 1).min(self.overview_overflow),
                &mut self.overview_scroll,
            ),
            KeyCode::Char('k') | KeyCode::Up if self.overview_can_scroll() => moved(
                self.overview_scroll.saturating_sub(1),
                &mut self.overview_scroll,
            ),
            KeyCode::Char('-') => self.change_window(false),
            KeyCode::Char('+') => self.change_window(true),
            _ => Answer::Idle,
        }
    }

    fn interfaces_key(&mut self, code: KeyCode) -> Answer {
        let last = self.interfaces().len().saturating_sub(1);
        let row = self.interface_row();
        self.interface_row = match code {
            KeyCode::Char('j') | KeyCode::Down if self.interfaces_can_step() => (row + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up if self.interfaces_can_step() => row.saturating_sub(1),
            _ => return Answer::Idle,
        };
        Answer::changed(self.interface_row != row)
    }

    fn timeline_key(&mut self, code: KeyCode) -> Answer {
        let entries = self.timeline();
        let last = entries.len().saturating_sub(1);
        let row = self.timeline_row();
        match code {
            KeyCode::Char('j' | 'k') | KeyCode::Down | KeyCode::Up if self.popup_can_scroll() => {
                scroll_step(code, &mut self.popup_scroll, self.popup_overflow + 1)
            }
            KeyCode::Char('j' | 'k') | KeyCode::Down | KeyCode::Up | KeyCode::Enter
                if self.popup.is_some() =>
            {
                Answer::Idle
            }
            KeyCode::Char('j') | KeyCode::Down if self.timeline_can_step() => {
                self.timeline_row = (row + 1).min(last);
                Answer::changed(self.timeline_row != row)
            }
            KeyCode::Char('k') | KeyCode::Up if self.timeline_can_step() => {
                self.timeline_row = row.saturating_sub(1);
                Answer::changed(self.timeline_row != row)
            }
            KeyCode::Enter if self.timeline_opens() => {
                self.popup = self
                    .selected_device()
                    .map(|device| device.name.clone())
                    .zip(entries.get(row).cloned());
                self.popup_scroll = 0;
                Answer::Did(Vec::new())
            }
            KeyCode::Char('-') => self.change_window(false),
            KeyCode::Char('+') => self.change_window(true),
            _ => Answer::Idle,
        }
    }

    fn change_window(&mut self, wider: bool) -> Answer {
        self.window = if wider {
            (self.window * 2).min(WINDOW_MAX)
        } else {
            (self.window / 2).max(WINDOW_MIN)
        };
        Answer::Did(vec![Command::Window(self.window)])
    }

    fn device_logs_key(&mut self, code: KeyCode) -> Answer {
        let following = self.device_logs_following();
        let scrolls = self.device_logs_can_scroll();
        if let Some(answer) =
            self.leave_newest(code, true, following, scrolls, Model::device_logs_key)
        {
            return answer;
        }
        match code {
            KeyCode::Char('f') if self.device_logs_can_pause() => {
                let following = self.device_logs.toggle();
                if following {
                    self.logs_scroll = 0;
                }
                Answer::Did(vec![Command::FollowDevice(following)])
            }
            KeyCode::Char('/') => self.device_logs.filter.start(),
            _ if scrolls && !self.device_logs.following => {
                let shown = self.shown_device_logs().len();
                let answer = scroll_step(code, &mut self.logs_scroll, shown);
                if self.log_lines_shown() && self.device_note().is_none() {
                    answer
                } else {
                    Answer::Idle
                }
            }
            _ => Answer::Idle,
        }
    }

    fn config_key(&mut self, code: KeyCode) -> Answer {
        let (shown, differences) = self.config_rows();
        let differences = differences.unwrap_or_default();
        let (jumps, scrolls) = self.config_moves();
        let jumps = jumps == Some(true);
        let scroll = self.config_scroll;
        match code {
            KeyCode::Char('/') => self.config_filter.start(),
            KeyCode::Char('v') if self.has_template() => {
                self.config_view = match self.config_view {
                    ConfigView::Intended => ConfigView::Running,
                    ConfigView::Running => ConfigView::Intended,
                };
                self.config_scroll = 0;
                Answer::Did(Vec::new())
            }
            KeyCode::Char('n') if jumps => {
                let next = differences.into_iter().find(|row| *row > scroll);
                moved(next.unwrap_or(scroll), &mut self.config_scroll)
            }
            KeyCode::Char('N') if jumps => {
                let next = differences.into_iter().rev().find(|row| *row < scroll);
                moved(next.unwrap_or(scroll), &mut self.config_scroll)
            }
            _ if scrolls => scroll_step(code, &mut self.config_scroll, shown),
            _ => Answer::Idle,
        }
    }

    fn list_key(&mut self, code: KeyCode) -> Answer {
        match code {
            KeyCode::Enter if self.stack_drawn().is_some() => {
                self.title_row = false;
                moved(Focus::Tabs, &mut self.focus)
            }
            KeyCode::Enter => Answer::Idle,
            _ => self.overview_key(code),
        }
    }

    fn overview_key(&mut self, code: KeyCode) -> Answer {
        let last = self.services.len().saturating_sub(1);
        let on_first = self.focus == Focus::List && self.service == 0 && !self.services.is_empty();
        match code {
            KeyCode::Char('j') | KeyCode::Down if self.title_row => {
                self.title_row = false;
                Answer::changed(!self.services.is_empty())
            }
            KeyCode::Char('k') | KeyCode::Up if on_first => moved(true, &mut self.title_row),
            KeyCode::Char('f') if self.can_open_logs() => {
                if let Some(logs) = self.logs.as_mut() {
                    logs.following = true;
                    logs.scroll = 0;
                }
                self.go_tab(Tab::Logs)
            }
            KeyCode::Char('j') | KeyCode::Down if self.services_can_step() => {
                moved((self.service + 1).min(last), &mut self.service)
            }
            KeyCode::Char('k') | KeyCode::Up if self.services_can_step() => {
                moved(self.service.saturating_sub(1), &mut self.service)
            }
            KeyCode::Enter if self.can_open_logs() => self.go_tab(Tab::Logs),
            _ => Answer::Idle,
        }
    }

    fn leave_newest(
        &mut self,
        code: KeyCode,
        newest_first: bool,
        following: bool,
        scrolls: bool,
        keys: fn(&mut Model, KeyCode) -> Answer,
    ) -> Option<Answer> {
        let away = if newest_first {
            matches!(code, KeyCode::Char('j') | KeyCode::Down)
        } else {
            matches!(code, KeyCode::Char('k') | KeyCode::Up)
        };
        if !(away && following && scrolls) {
            return None;
        }
        let paused = keys(self, KeyCode::Char('f'));
        Some(paused.and(keys(self, code)))
    }

    fn logs_key(&mut self, code: KeyCode) -> Answer {
        if !self.logs_open() {
            return Answer::Idle;
        }
        let scrolls = self.logs_can_scroll();
        let following = self.logs_following();
        if let Some(answer) = self.leave_newest(code, false, following, scrolls, Model::logs_key) {
            return answer;
        }
        let pauses = self.logs_can_pause();
        let Some(logs) = self.logs.as_mut() else {
            return Answer::Idle;
        };
        let shown = logs.shown();
        let before = logs.scroll.min(shown);
        match code {
            KeyCode::Char('f') if pauses => {
                logs.following = !logs.following;
                if logs.following {
                    logs.scroll = 0;
                }
                return Answer::Did(vec![Command::Follow(logs.following)]);
            }
            KeyCode::Char('/') => return logs.filter.start(),
            KeyCode::Char('j') | KeyCode::Down if scrolls && !logs.following => {
                logs.scroll = logs.scroll.saturating_sub(1);
            }
            KeyCode::Char('k') | KeyCode::Up if scrolls && !logs.following => {
                logs.scroll = (logs.scroll + 1).min(shown.saturating_sub(1));
            }
            _ => return Answer::Idle,
        }
        Answer::changed(logs.scroll.min(shown) != before)
    }

    fn go_tab(&mut self, target: Tab) -> Answer {
        let before = (self.tab, self.focus);
        self.tab = target;
        if target == Tab::Logs {
            self.focus = Focus::Tabs;
        }
        self.settle_focus();
        Answer::changed((self.tab, self.focus) != before)
    }

    pub(crate) fn on_refused_row(&self) -> bool {
        self.refused(self.selected_stack())
    }

    fn refused(&self, index: usize) -> bool {
        self.stacks
            .get(index)
            .is_some_and(|stack| stack.refused.is_some())
    }

    fn keep_service(&mut self) -> Vec<Command> {
        if self.workbench != Workbench::Services || self.in_first_chooser() {
            return Vec::new();
        }
        let tabs = self.service_tabs();
        if !tabs.contains(&self.tab) {
            self.tab = Tab::Overview;
            self.settle_focus();
        }
        let service = self
            .services
            .get(self.service)
            .filter(|_| tabs.contains(&Tab::Logs))
            .map(|row| row.name.clone());
        let mut commands = Vec::new();
        if service.is_some() && !self.depends_asked {
            self.depends_asked = true;
            commands.push(Command::Depends(self.selected));
        }
        if self.logs.as_ref().map(|logs| &logs.service) == service.as_ref() {
            return commands;
        }
        if self.logs.take().is_some() {
            commands.push(Command::CloseLogs);
        }
        if let Some(service) = service {
            self.logs = Some(LogsState {
                service: service.clone(),
                lines: Vec::new(),
                following: true,
                filter: TypedText::default(),
                scroll: 0,
            });
            commands.push(Command::OpenLogs {
                stack: self.selected,
                service,
            });
        }
        commands
    }
}

pub fn handle(model: &mut Model, key: KeyEvent) -> Vec<Command> {
    let mut commands = take_key_or_say_where(model, key);
    commands.extend(model.step_aside());
    commands.extend(model.keep_service());
    model.keep_alert();
    model.keep_marked_device();
    model.keep_mark();
    model.keep_entry();
    commands
}

enum Out {
    Fold,
    Prompt,
    Logs,
    Popup,
    Focus(Focus),
}

pub(crate) const FOLLOW: Action = Action {
    key: 'f',
    workbench: Workbench::Services,
    row: Row::Service,
    name: "logs",
    flags: &["--follow"],
    hint: "logs",
    ask: Ask::No,
    sudo: false,
    hands_back: HandsBack::Nothing,
    login: false,
};

pub(crate) const SONDA_ACTIONS: [Action; 3] = [
    sonda_action('n', "load scenario", "scenario-load"),
    sonda_action('d', "delete scenario", "scenario-delete"),
    sonda_action('r', "refresh", "scenarios"),
];

const fn sonda_action(key: char, hint: &'static str, name: &'static str) -> Action {
    Action {
        key,
        workbench: Workbench::Services,
        row: Row::Stack,
        name,
        flags: &[],
        hint,
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    }
}

impl Model {
    pub(crate) fn sonda_place(&self) -> bool {
        !self.chooser
            && self.workbench == Workbench::Services
            && matches!(self.focus, Focus::Tabs | Focus::Lines)
            && self.tab == Tab::Sonda
    }

    pub(crate) fn layer_open(&self) -> bool {
        self.chooser || self.help || self.menu.is_some()
    }

    fn takes_notice(&self, key: KeyEvent) -> bool {
        key.kind == KeyEventKind::Press
            && (key.modifiers - KeyModifiers::SHIFT).is_empty()
            && self.question.is_none()
            && !self.in_session()
            && !self.too_small()
            && !self.typing()
            && !self.prompting()
    }

    fn watches(&self, code: KeyCode) -> bool {
        let action = ACTIONS
            .iter()
            .any(|action| KeyCode::Char(action.key) == code);
        (keymap::key(code).is_some() || action) && !self.typing() && !self.prompting()
    }
}

fn nothing_to_do(action: &Action) -> String {
    format!("{} {}: nothing to do here", action.key, action.hint)
}

pub(crate) fn works_on(action: &Action) -> String {
    let thing = match action.row {
        Row::Stack => "an environment",
        Row::Service => "a service row",
        Row::Device | Row::Node => "a device",
        Row::Interface => "an interface",
        Row::Chapter => "a chapter",
        Row::Lab(_) | Row::EveryNode => "a lab",
    };
    format!("{} works on {thing}", action.key)
}

const TESTED: [(status::Service, &[&str]); 3] = [
    (status::Service::Metrics, &["2.52", "3.14"]),
    (status::Service::Logs, &["3.1", "3.6"]),
    (status::Service::Alerts, &["0.26", "0.34"]),
];

pub(crate) fn major_minor(version: &str) -> String {
    let minor: Vec<&str> = version.trim_start_matches('v').split('.').take(2).collect();
    minor.join(".")
}

fn untested(service: status::Service, version: &str) -> Option<String> {
    let (_, tested) = TESTED.iter().find(|(known, _)| *known == service)?;
    let name = status::row(service).tool;
    (!tested.contains(&major_minor(version).as_str())).then(|| {
        format!(
            "{name} {version} is not a version nobs was tested with (tested: {})",
            tested.join(", ")
        )
    })
}

fn take_key(model: &mut Model, key: KeyEvent) -> Answer {
    if key.kind != KeyEventKind::Press {
        return Answer::Idle;
    }
    model.notice = None;
    if model.in_session() {
        return model.typed_key(key);
    }
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let quit = match key.code {
        KeyCode::Char('c') => control,
        KeyCode::Char('q') => !control && !alt && !model.types_q(),
        _ => false,
    };
    let ctrl_c = quit && control;
    if ctrl_c && model.active().is_some() {
        return Answer::Did(model.stop());
    }
    if !ctrl_c && !model.too_small() {
        if let Some(question) = model.question.take() {
            return model.answer(question, key);
        }
    }
    let (sessions, action) = model.live();
    if quit && (action || (!ctrl_c && !sessions.is_empty())) {
        if model.too_small() {
            return Answer::Idle;
        }
        model.question = Some(Question::Quit { sessions, action });
        return Answer::Did(Vec::new());
    }
    if quit {
        model.quit = true;
        model.exit_code = i32::from(model.in_first_chooser());
        return Answer::Did(model.quit_commands());
    }
    if control || alt || model.too_small() {
        return Answer::Idle;
    }
    if let Some(press) = row_press(key.code).filter(|_| !model.types_q()) {
        return (0..model.page())
            .fold(Answer::Idle, |answer, _| answer.and(take_key(model, press)));
    }
    if model.help {
        return match key.code {
            KeyCode::Char('?') if !model.help_all => {
                model.help_all = true;
                model.help_scroll = 0;
                Answer::Did(Vec::new())
            }
            KeyCode::Char('?' | 'h') | KeyCode::Esc | KeyCode::Left => {
                moved(false, &mut model.help)
            }
            KeyCode::Char('j') | KeyCode::Down if model.help_can_scroll() => moved(
                (model.help_scroll + 1).min(model.help_overflow),
                &mut model.help_scroll,
            ),
            KeyCode::Char('k') | KeyCode::Up if model.help_can_scroll() => {
                moved(model.help_scroll.saturating_sub(1), &mut model.help_scroll)
            }
            _ => Answer::Idle,
        };
    }
    if let Some(row) = model.menu {
        return model.menu_key(key.code, row);
    }
    if model.chooser {
        return model.chooser_key(key.code);
    }
    model.workbench_key(key)
}

fn take_key_or_say_where(model: &mut Model, key: KeyEvent) -> Vec<Command> {
    let open = model.takes_notice(key);
    let watched = open && model.watches(key.code);
    let answer = take_key(model, key);
    match (&answer, key.code) {
        (Answer::Said(text), _) => model.notice = Some(text.clone()),
        (Answer::Idle, code) if watched => model.notice = keymap::idle_text(model, code),
        (Answer::Idle, KeyCode::Char(typed)) if open => {
            model.notice = Some(format!("{typed} is not a key here: ? shows the keys"));
        }
        _ => {}
    }
    answer.commands()
}

fn row_press(code: KeyCode) -> Option<KeyEvent> {
    let row = match code {
        KeyCode::PageDown => 'j',
        KeyCode::PageUp => 'k',
        _ => return None,
    };
    Some(KeyEvent::new(KeyCode::Char(row), KeyModifiers::NONE))
}

pub fn stacks(lab: Option<&Located>, environments: Vec<Found>) -> Result<Vec<Stack>, String> {
    let environments = environments.into_iter().map(|found| match found {
        Found::Readable { name, folder, .. } => environment_stack(name, folder),
        Found::Refused {
            name,
            folder,
            reason,
        } => refused_row(name, folder, reason),
    });
    match lab {
        Some(lab) if matches!(lab.kind, Kind::BookLab(_)) => {
            let mut stacks = book_stacks(lab)?;
            stacks.extend(environments);
            Ok(stacks)
        }
        Some(lab) if matches!(lab.kind, Kind::LabcliLab) => Ok(vec![lab_stack(lab)?]),
        _ => {
            if let Some(lab) = lab {
                read_env(&lab.dir)?;
            }
            Ok(environments.collect())
        }
    }
}

pub fn sonda_only(here: &Path) -> Result<Stack, String> {
    Ok(Stack {
        name: "sonda only".to_string(),
        kind: StackKind::Sonda,
        path: here.to_path_buf(),
        compose: here.to_path_buf(),
        project: None,
        env: read_env(here)?,
        shows_sonda: true,
        environment: None,
        refused: None,
    })
}

fn environment_stack(name: String, dir: PathBuf) -> Stack {
    let located = locate(&dir, Some(&dir))
        .ok()
        .filter(|located| matches!(located.kind, Kind::Environment(_)));
    Stack {
        kind: StackKind::Environment,
        compose: located.as_ref().map_or_else(
            || dir.join("docker-compose.yml"),
            |located| located.compose(None),
        ),
        project: located
            .as_ref()
            .and_then(Located::project)
            .map(str::to_string),
        env: read_env(&dir).unwrap_or_default(),
        environment: located.as_ref().map(Located::environment),
        name,
        path: dir,
        shows_sonda: false,
        refused: None,
    }
}

fn refused_row(name: String, dir: PathBuf, reason: String) -> Stack {
    Stack {
        name,
        kind: StackKind::Environment,
        compose: dir.join("docker-compose.yml"),
        path: dir,
        project: None,
        env: EnvPairs::default(),
        shows_sonda: false,
        environment: None,
        refused: Some(reason),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    Readable,
    OnlyRefused,
    NoEnvironment,
}

pub fn held(stacks: &[Stack]) -> Held {
    if stacks.iter().any(watched) {
        Held::Readable
    } else if stacks.iter().any(|stack| stack.refused.is_some()) {
        Held::OnlyRefused
    } else {
        Held::NoEnvironment
    }
}

fn book_stacks(lab: &Located) -> Result<Vec<Stack>, String> {
    let chapters = lab::scenarios(&lab.dir)?;
    let env = read_env(&lab.dir)?;
    Ok(chapters
        .into_iter()
        .map(|chapter| Stack {
            compose: lab.compose(Some(&chapter)),
            name: chapter,
            kind: StackKind::BookLab,
            path: lab.dir.clone(),
            project: lab.project().map(str::to_string),
            env: env.clone(),
            shows_sonda: false,
            environment: Some(lab.environment()),
            refused: None,
        })
        .collect())
}

fn lab_stack(lab: &Located) -> Result<Stack, String> {
    Ok(Stack {
        name: folder_name(&lab.dir),
        kind: StackKind::Lab,
        path: lab.dir.clone(),
        compose: lab.compose(None),
        project: lab.project().map(str::to_string),
        env: read_env(&lab.dir)?,
        shows_sonda: false,
        environment: Some(lab.environment()),
        refused: None,
    })
}

fn folder_name(dir: &Path) -> String {
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn located_name(lab: &Located) -> (String, &'static str) {
    match &lab.kind {
        Kind::Environment(environment) => (environment.name.clone(), "environment"),
        Kind::BookLab(_) => (folder_name(&lab.dir), "book lab"),
        Kind::LabcliLab => (folder_name(&lab.dir), "lab"),
    }
}

pub fn kind_text(kind: StackKind) -> &'static str {
    match kind {
        StackKind::Environment => "environment",
        StackKind::BookLab => "book lab",
        StackKind::Lab => "lab",
        StackKind::Sonda => "sonda only",
    }
}

pub(crate) fn env_value<'a>(env: &'a EnvPairs, name: &str) -> Option<&'a str> {
    env.get(name).filter(|value| !value.trim().is_empty())
}

fn sonda_address<'a>(flag: Option<&'a str>, stack: Option<&'a Stack>) -> Option<&'a str> {
    flag.or_else(|| {
        let setting = status::row(status::Service::Sonda).setting?;
        stack.and_then(|stack| env_value(&stack.env, setting))
    })
}

fn sonda_set(flag: Option<&str>, stack: &Stack) -> bool {
    stack.shows_sonda || sonda_address(flag, Some(stack)).is_some()
}

pub(crate) fn sonda_url(flag: Option<&str>, stack: Option<&Stack>) -> String {
    match sonda_address(flag, stack) {
        Some(url) => url.to_string(),
        None if stack.is_some_and(|stack| stack.kind != StackKind::Sonda) => {
            status::row(status::Service::Sonda).default.to_string()
        }
        None => Sonda::DEFAULT_URL.to_string(),
    }
}

pub(crate) fn watched(stack: &Stack) -> bool {
    stack.kind != StackKind::Sonda && stack.refused.is_none()
}

fn service_session(service: &str) -> String {
    format!("service {service}")
}

pub(crate) fn runs_service_actions(stack: &Stack) -> bool {
    matches!(stack.kind, StackKind::Environment | StackKind::BookLab) && !external(stack)
}

pub(crate) fn external(stack: &Stack) -> bool {
    stack
        .environment
        .as_ref()
        .is_some_and(|environment| environment.services.host == Host::External)
}

fn error_source(service: status::Service) -> &'static str {
    status::row(service).word
}

fn health_of(health: &[Health], name: &str, state: &str) -> Option<String> {
    if state != RUNNING && state != EXTERNAL {
        return None;
    }
    health
        .iter()
        .find(|entry| entry.service == name)
        .map(|entry| entry.state.clone())
}

fn scroll_step(code: KeyCode, scroll: &mut usize, shown: usize) -> Answer {
    match code {
        KeyCode::Char('j') | KeyCode::Down => {
            moved((*scroll + 1).min(shown.saturating_sub(1)), scroll)
        }
        KeyCode::Char('k') | KeyCode::Up => moved(scroll.saturating_sub(1), scroll),
        _ => Answer::Idle,
    }
}

fn moved<T: PartialEq>(next: T, held: &mut T) -> Answer {
    let changed = *held != next;
    *held = next;
    Answer::changed(changed)
}

fn keep_last(lines: &mut Vec<String>) -> Drain<'_, String> {
    let extra = lines.len().saturating_sub(LOG_LINES);
    lines.drain(..extra)
}

fn push_line(run: &mut Run, view: &mut RunView, line: String) {
    run.lines.push(line);
    view.rows.take();
    let left = keep_last(&mut run.lines);
    if !view.following {
        view.cut.extend(left);
    }
}

pub(crate) fn stamped(line: &str) -> (&str, &str) {
    line.split_once(' ').unwrap_or(("", line))
}

fn clock(wall: SystemTime) -> String {
    let seconds = wall
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
        % 86_400;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use nobs_core::lab_vars;
    use nobs_core::locate::locate;
    use nobs_core::sot::Fixed;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    use std::sync::mpsc::{self, Sender};

    use super::*;
    use crate::actions::{arguments, granted, Action};
    use crate::pty::tests::{Call, FakeTerminals};
    use crate::pty::{Terminals, Wire};
    use crate::screen::tests::painted_on;
    use crate::screen::{help_entries, key_line};
    use crate::terminal::State;

    const TWO: &str = r#"{"scenarios":[{"id":"a1","name":"cpu","state":"running"},{"id":"b2","name":"mem","state":"paused"}]}"#;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    pub(crate) fn code(model: &mut Model, code: KeyCode) -> Vec<Command> {
        handle(model, key(code))
    }

    fn ch(model: &mut Model, typed: char) -> Vec<Command> {
        code(model, KeyCode::Char(typed))
    }

    fn typed(model: &mut Model, text: &str) {
        for letter in text.chars() {
            ch(model, letter);
        }
    }

    pub(crate) fn fixture(relative: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures")
            .join(relative)
    }

    pub(crate) fn stack(name: &str, env: &[(&str, &str)]) -> Stack {
        let path = PathBuf::from("/ws").join(name);
        Stack {
            name: name.to_string(),
            kind: StackKind::Environment,
            compose: path.join("docker-compose.yml"),
            path,
            project: Some(name.to_string()),
            env: env
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            shows_sonda: false,
            environment: None,
            refused: None,
        }
    }

    pub(crate) const REASON: &str = "kind: no longer used; nobs.toml now describes an environment";

    pub(crate) fn refused_stack(name: &str) -> Stack {
        Stack {
            refused: Some(REASON.to_string()),
            ..stack(name, &[])
        }
    }

    fn target(server: Option<&str>) -> SondaTarget {
        SondaTarget {
            server: server.map(str::to_string),
            api_key: None,
        }
    }

    pub(crate) const USER: &str = "nobs-t-x";
    pub(crate) const SECRET: &str = "nobs-t-not-a-secret";

    pub(crate) fn finding(user: Option<&'static str>, password: Option<&'static str>) -> Lookup {
        Arc::new(move |name| {
            match name {
                device::USER => user,
                device::PASSWORD => password,
                _ => None,
            }
            .map(str::to_string)
        })
    }

    pub(crate) fn start(stacks: Vec<Stack>) -> Start {
        Start {
            lab: None,
            nodes: None,
            topology: None,
            stacks,
            sonda: target(None),
            home: Workbench::Services,
            chooser: true,
            source: None,
            source_error: None,
            source_service: None,
            backend: None,
            urls: Urls::defaults(),
            program: PathBuf::from("/bin/nobs"),
            login: finding(Some(USER), Some(SECRET)),
        }
    }

    fn opened(names: &[&str]) -> Model {
        opened_among(names.iter().map(|name| stack(name, &[])).collect())
    }

    pub(crate) fn environment_start(stacks: Vec<Stack>) -> Start {
        let own = &stacks[0];
        let mut lab = environment_located("file");
        lab.dir = own.path.clone();
        if let Kind::Environment(environment) = &mut lab.kind {
            match &own.environment {
                Some(written) => *environment = written.clone(),
                None => environment.name = own.name.clone(),
            }
        }
        Start {
            nodes: lab.nodes(),
            topology: Some(lab.topology()),
            backend: Some(lab.environment().sot.backend),
            lab: Some(lab),
            source: Some(environment_source()),
            home: Workbench::Devices,
            chooser: false,
            ..start(stacks)
        }
    }

    pub(crate) fn opened_among(stacks: Vec<Stack>) -> Model {
        let mut model = Model::new(environment_start(stacks));
        ch(&mut model, '2');
        model
    }

    pub(crate) fn chooser(names: &[&str]) -> Model {
        let stacks = names.iter().map(|name| stack(name, &[])).collect();
        Model::new(start(stacks))
    }

    pub(crate) fn sonda_stack() -> Stack {
        sonda_only(Path::new("/nonexistent-sonda-folder")).unwrap()
    }

    pub(crate) fn sonda_tab() -> Model {
        Model::new(Start {
            chooser: false,
            urls: Urls {
                set: vec![status::Service::Sonda],
                ..Urls::defaults()
            },
            ..start(vec![sonda_stack()])
        })
    }

    pub(crate) fn row(name: &str, state: &str) -> lab::Service {
        lab::Service {
            name: name.to_string(),
            state: state.to_string(),
            health: String::new(),
            port: None,
            age: None,
            image: None,
            exit_code: None,
            status: None,
            publishers: Vec::new(),
        }
    }

    pub(crate) fn every_service_up(index: usize) -> Update {
        let names: Vec<&str> = SERVICES.iter().map(|row| row.compose).collect();
        let rows = names.iter().map(|name| row(name, RUNNING)).collect();
        Update::Services(index, defined(&names), Ok(rows))
    }

    pub(crate) fn defined(names: &[&str]) -> Result<Vec<String>, String> {
        Ok(names.iter().map(|name| name.to_string()).collect())
    }

    fn names_of(rows: &[lab::Service]) -> Vec<String> {
        let mut names: Vec<String> = rows.iter().map(|row| row.name.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    pub(crate) fn listing(index: usize, listed: Result<Vec<lab::Service>, String>) -> Update {
        let defined = Ok(listed.as_deref().map(names_of).unwrap_or_default());
        Update::Services(index, defined, listed)
    }

    fn with_services(model: &mut Model, names: &[&str]) {
        let rows = names.iter().map(|name| row(name, "running")).collect();
        model.apply(listing(0, Ok(rows)));
    }

    fn snapshot(model: &Model) -> String {
        format!(
            "{:?}",
            (
                model.chooser(),
                model.workbench(),
                model.focus(),
                model.tab(),
                model.selected_stack(),
                model.typed_filter(),
                model.typing(),
                model.selected_service(),
                model.help(),
                model.run_pane(),
                model.quit(),
                model.error().is_some()
            )
        )
    }

    fn small(model: &mut Model, columns: u16, rows: u16) {
        model.tick(Instant::now(), UNIX_EPOCH, (columns, rows));
    }

    pub(crate) fn sonda_rows(model: &mut Model) {
        model.apply(Update::Sonda(data::Update {
            at: Instant::now(),
            list: Ok(TWO.to_string()),
            selected: None,
        }));
    }

    fn every_state() -> Vec<(&'static str, Model)> {
        let mut states = vec![
            ("services list", opened(&["a", "b"])),
            ("chooser", chooser(&["a"])),
        ];
        let mut tabs = opened(&["a"]);
        code(&mut tabs, KeyCode::Enter);
        states.push(("services tabs", tabs));
        let mut devices = opened(&["a"]);
        ch(&mut devices, '1');
        states.push(("devices", devices));
        let mut help = opened(&["a"]);
        ch(&mut help, '?');
        states.push(("help", help));
        let mut tiny = opened(&["a"]);
        small(&mut tiny, 10, 5);
        states.push(("too small", tiny));
        let mut typing = opened(&["a"]);
        ch(&mut typing, '/');
        states.push(("typing", typing));
        let mut prompt = sonda_tab();
        ch(&mut prompt, 'n');
        states.push(("sonda prompt", prompt));
        states
    }

    #[test]
    fn q_and_ctrl_c_quit_in_every_state_and_the_chooser_exits_with_1() {
        for (name, mut model) in every_state() {
            if name == "typing" || name == "sonda prompt" {
                continue;
            }
            assert_eq!(ch(&mut model, 'q'), [Command::Quit], "{name}");
            assert!(model.quit(), "{name}");
            assert_eq!(model.exit_code(), i32::from(name == "chooser"), "{name}");
        }
        for (name, mut model) in every_state() {
            let ctrl_c = with(KeyCode::Char('c'), KeyModifiers::CONTROL);
            assert_eq!(handle(&mut model, ctrl_c), [Command::Quit], "{name}");
            assert!(model.quit(), "{name}");
            assert_eq!(model.exit_code(), i32::from(name == "chooser"), "{name}");
        }
    }

    #[test]
    fn e_reopens_the_chooser_from_any_workbench_and_esc_h_or_left_go_back_to_the_view_it_left() {
        for bench in ['1', '2', '3'] {
            for back in [KeyCode::Esc, KeyCode::Char('h'), KeyCode::Left] {
                let mut model = opened(&["a", "b"]);
                ch(&mut model, bench);
                code(&mut model, KeyCode::Tab);
                let before = snapshot(&model);

                assert_eq!(ch(&mut model, 'e'), []);
                assert!(model.chooser() && model.chooser_reopened(), "{bench}");
                ch(&mut model, 'j');
                code(&mut model, back);

                assert_eq!(snapshot(&model), before, "{bench} {back:?}");
            }
        }
    }

    #[test]
    fn enter_in_the_reopened_chooser_asks_for_the_row_and_q_there_exits_with_0() {
        let mut model = opened(&["a", "b"]);

        assert_eq!(pick_stack(&mut model, 'j'), []);
        assert_eq!(model.take_pick(), Some(1));

        assert_eq!(ch(&mut model, 'q'), [Command::Quit]);
        assert_eq!(model.exit_code(), 0);
    }

    #[test]
    fn a_pick_of_another_environment_is_recorded_once_and_changes_nothing_else() {
        let rows = || vec![stack("a", &[]), stack("b", &[]), sonda_stack()];
        let first = || Model::new(start(rows()));
        let reopened = || {
            let mut model = opened_among(rows());
            ch(&mut model, 'e');
            model
        };
        let cases = [
            ("", first(), 0),
            ("j", first(), 1),
            ("jj", first(), 2),
            ("j", reopened(), 1),
            ("jj", reopened(), 2),
        ];
        for (moves, mut model, row) in cases {
            typed(&mut model, moves);
            let before = (snapshot(&model), frame(&model));
            for inward in IN_KEYS {
                assert_eq!(code(&mut model, inward), [], "{inward:?} {row}");
                assert_eq!((snapshot(&model), frame(&model)), before, "{inward:?}");
                assert_eq!(model.take_pick(), Some(row), "{inward:?}");
                assert_eq!(model.take_pick(), None, "{inward:?}");
            }
        }

        let mut model = opened_among(vec![stack("a", &[]), refused_stack("old-lab")]);
        assert_eq!(pick_stack(&mut model, 'j'), []);
        assert!(model.chooser());
        assert_eq!(model.take_pick(), None);
    }

    #[test]
    fn a_pick_of_the_open_row_only_closes_the_chooser() {
        let mut environment_of_the_book = book_lab_with(book_rows());
        typed(&mut environment_of_the_book, "ejj");
        code(&mut environment_of_the_book, KeyCode::Enter);
        assert_eq!(environment_of_the_book.selected_stack(), 2);
        let models = [
            opened_among(vec![stack("a", &[]), stack("b", &[])]),
            sonda_tab(),
            book_lab_with(book_rows()),
            environment_of_the_book,
        ];
        for mut model in models {
            let before = (snapshot(&model), frame(&model));
            ch(&mut model, 'e');

            assert_eq!(code(&mut model, KeyCode::Enter), []);

            assert_eq!((snapshot(&model), frame(&model)), before);
            assert_eq!(model.take_pick(), None);
        }
    }

    fn book_rows() -> Vec<Stack> {
        let dir = fixture("book-lab");
        let located = locate(&dir, Some(&dir)).unwrap();
        let mut rows = stacks(Some(&located), Vec::new()).unwrap();
        rows.push(Stack {
            path: dir,
            ..stack("book-lab", &[])
        });
        rows.push(Stack {
            kind: StackKind::BookLab,
            ..stack("ch9", &[])
        });
        rows
    }

    #[test]
    fn only_another_row_of_the_open_labs_folder_is_selected_in_place_whatever_its_kind() {
        let mut model = book_lab_with(book_rows());

        for (step, row, kind) in [
            ('j', 1, StackKind::BookLab),
            ('j', 2, StackKind::Environment),
            ('k', 1, StackKind::BookLab),
            ('j', 2, StackKind::Environment),
        ] {
            assert_eq!(pick_stack(&mut model, step), [Command::SelectStack(row)]);
            assert!(!model.chooser());
            assert_eq!(model.selected_stack(), row);
            assert_eq!(model.stacks()[row].kind, kind);
            assert_eq!(model.take_pick(), None);
        }

        assert_eq!(pick_stack(&mut model, 'j'), []);
        assert!(model.chooser());
        assert_eq!(model.take_pick(), Some(3));
    }

    fn with_packt(mut model: Model) -> Model {
        model.stacks.push(stack("packt", &[]));
        model.states.push(StackState::Unknown);
        model.defined.push(None);
        model
    }

    fn live(action: bool, session: bool) -> (Model, Option<u64>) {
        let mut model = with_packt(lab_devices_model());
        if action {
            ch(&mut model, 'g');
            assert_eq!(state(&model), RunState::Running);
        }
        let id = session.then(|| opened_id(&ch(&mut model, 't')).unwrap());
        leave(&mut model);
        model.clear_notice();
        (model, id)
    }

    fn asks_to_open_packt(model: &mut Model) -> bool {
        assert_eq!(pick_stack(model, 'j'), []);
        assert_eq!(model.take_pick(), Some(1));
        model.ask_to_open(1)
    }

    #[test]
    fn y_closes_what_is_live_and_the_pick_comes_back_only_after_the_action_ended() {
        for (action, session, words) in [
            (
                true,
                false,
                "an action is running: stop it and open packt? y/n",
            ),
            (
                true,
                true,
                "an action is running and 1 terminal session is open: nobs-t-srl1\nstop it, close them and open packt? y/n",
            ),
            (
                false,
                true,
                "1 terminal session is open: nobs-t-srl1\nopen packt and close them? y/n",
            ),
        ] {
            let (mut model, id) = live(action, session);
            assert!(asks_to_open_packt(&mut model), "{words}");
            assert_eq!(model.question().unwrap().text(), words);
            assert_eq!(model.take_pick(), None, "{words}");

            let mut sent: Vec<Command> = id.map(Command::TermClose).into_iter().collect();
            sent.extend(action.then_some(Command::Stop));
            assert_eq!(ch(&mut model, 'y'), sent, "{words}");
            assert!(model.chooser(), "{words}");
            if action {
                assert_eq!(state(&model), RunState::Stopping);
                assert!(screen_text(&model).contains("stopping"), "{words}");
                assert_eq!(model.take_pick(), None, "{words}");
                model.apply(Update::ActionEnded(End::Stopped));
            }

            assert_eq!(model.take_pick(), Some(1), "{words}");
            assert!(!model.ask_to_open(1), "{words}");
            assert_eq!(model.question(), None, "{words}");
        }

        let (mut model, _) = live(false, false);
        assert!(!asks_to_open_packt(&mut model));

        let (mut model, _) = live(true, false);
        assert!(asks_to_open_packt(&mut model));
        model.apply(Update::ActionEnded(End::Exited(0)));
        assert_eq!(model.take_pick(), None);
        assert_eq!(ch(&mut model, 'y'), []);
        assert_eq!(model.take_pick(), Some(1));
    }

    #[test]
    fn a_waiting_pick_starts_no_sudo_question_and_no_second_run() {
        let (model, _) = sudo_started('X');
        let mut model = with_packt(model);
        ch(&mut model, 'e');
        assert!(model.ask_to_open(2));
        assert_eq!(ch(&mut model, 'y'), [Command::Stop]);

        assert_eq!(refuse_sudo(&mut model, "destroy"), []);

        assert_eq!(state(&model), RunState::Ended(End::Exited(1)));
        assert_eq!(model.take_pick(), Some(2));
    }

    #[test]
    fn any_other_key_keeps_the_action_and_the_chooser() {
        let seen = |model: &Model| {
            (
                terminal_snapshot(model),
                state(model),
                frame(model),
                model.sessions.live().count(),
            )
        };
        for other in [
            KeyCode::Char('n'),
            KeyCode::Char('j'),
            KeyCode::Char('q'),
            KeyCode::Char('Y'),
            KeyCode::Enter,
            KeyCode::Esc,
        ] {
            let (mut model, _) = live(true, true);
            ch(&mut model, 'e');
            ch(&mut model, 'j');
            let before = seen(&model);
            code(&mut model, KeyCode::Enter);
            assert_eq!(model.take_pick(), Some(1));
            assert!(model.ask_to_open(1));

            assert_eq!(code(&mut model, other), [], "{other:?}");

            assert_eq!(seen(&model), before, "{other:?}");
            assert!(model.chooser(), "{other:?}");
            assert_eq!(state(&model), RunState::Running, "{other:?}");
            model.apply(Update::ActionEnded(End::Exited(0)));
            assert_eq!(model.take_pick(), None, "{other:?}");
        }
    }

    #[test]
    fn an_action_that_did_not_stop_opens_nothing_and_a_second_pick_asks_nothing() {
        let (mut model, _) = live(true, false);
        asks_to_open_packt(&mut model);
        ch(&mut model, 'y');

        model.apply(Update::ActionEnded(End::NotStopped { group: 4242 }));

        let words = "packt not opened: the action did not stop: a program it started is still running in process group 4242";
        assert_eq!(model.notice(), Some(words));
        let shown: Vec<String> = key_line(&model, 60)
            .iter()
            .map(|line| line.trim().to_string())
            .collect();
        assert_eq!(shown.join(" "), words);
        assert!(model.chooser());
        assert_eq!(model.take_pick(), None);

        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(model.take_pick(), Some(1));
        assert!(!model.ask_to_open(1));
    }

    #[test]
    fn a_start_that_failed_keeps_the_chooser_open_and_says_why() {
        let mut model = opened(&["a", "packt"]);
        pick_stack(&mut model, 'j');
        assert_eq!(model.take_pick(), Some(1));

        model.not_opened(1, "no .env");

        assert!(model.chooser());
        assert_eq!(model.notice(), Some("packt not opened: no .env"));
    }

    #[test]
    fn esc_in_the_chooser_forgets_the_waiting_pick_and_the_stop_goes_on() {
        let (mut model, _) = live(true, false);
        asks_to_open_packt(&mut model);
        ch(&mut model, 'y');

        assert_eq!(code(&mut model, KeyCode::Esc), []);

        assert!(!model.chooser());
        assert_eq!(state(&model), RunState::Stopping);
        model.apply(Update::ActionEnded(End::Stopped));
        assert_eq!(model.take_pick(), None);
        assert_eq!(model.selected_stack(), 0);
        assert!(!model.quit());
    }

    #[test]
    fn a_quit_wins_over_a_waiting_pick() {
        for (answer, ends_first) in [('y', false), ('y', true), ('n', true)] {
            let (mut model, _) = live(true, false);
            asks_to_open_packt(&mut model);
            ch(&mut model, 'y');
            ch(&mut model, 'q');
            assert_eq!(
                model.question().unwrap().text(),
                "an action is running: stop it and quit? y/n"
            );
            if ends_first {
                model.apply(Update::ActionEnded(End::Stopped));
                assert_eq!(model.take_pick(), None);
            }
            ch(&mut model, answer);
            if !ends_first {
                model.apply(Update::ActionEnded(End::Stopped));
            }

            assert_eq!(model.quit(), answer == 'y', "{answer} {ends_first}");
            let pick = (answer == 'n').then_some(1);
            assert_eq!(model.take_pick(), pick, "{answer} {ends_first}");
        }
    }

    #[test]
    fn the_sonda_data_of_the_open_environment_stays_when_the_cursor_of_the_chooser_moves() {
        let own = stack("a", &[("SONDA_SERVER_URL", "http://a:1")]);
        let mut model = opened_among(vec![own, stack("b", &[]), sonda_stack()]);
        model.apply(listing(0, Ok(Vec::new())));
        sonda_rows(&mut model);
        let seen = |model: &Model| (model.sonda().rows().len(), url_of(model));
        assert_eq!(seen(&model), (2, "http://a:1".to_string()));

        for typed in ['e', 'j', 'j', 'k'] {
            assert_eq!(ch(&mut model, typed), [], "{typed}");
            assert_eq!(model.ask_changes(), [], "{typed}");
            assert_eq!(seen(&model), (2, "http://a:1".to_string()), "{typed}");
        }
    }

    fn with(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn q_is_a_typed_letter_while_typing_and_in_a_sonda_question_and_ctrl_c_still_quits() {
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, '/');
        assert_eq!(ch(&mut model, 'q'), []);
        assert!(!model.quit());
        assert_eq!(model.typed_filter(), Some("q"));
        let ctrl_c = with(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(handle(&mut model, ctrl_c), [Command::Quit]);
        assert!(model.quit());

        let mut model = logs_open("grafana");
        model.apply(Update::Logs(
            0,
            "grafana".to_string(),
            Ok(timed(&["quiet", "loud"])),
        ));
        ch(&mut model, '/');
        assert_eq!(ch(&mut model, 'q'), []);
        assert!(!model.quit());
        assert_eq!(shown(&model), ["quiet"]);

        let mut model = sonda_tab();
        ch(&mut model, 'n');
        assert_eq!(ch(&mut model, 'q'), []);
        assert!(!model.quit());
        assert_eq!(model.sonda().prompt(), &Prompt::Path("q".to_string()));

        let mut model = sonda_tab();
        sonda_rows(&mut model);
        ch(&mut model, 'd');
        assert_eq!(ch(&mut model, 'q'), []);
        assert!(!model.quit());
        assert_eq!(model.sonda().prompt(), &Prompt::None);
        assert_eq!(ch(&mut model, 'q'), [Command::Quit]);

        let mut model = opened(&["a"]);
        ch(&mut model, '/');
        small(&mut model, 10, 5);
        assert_eq!(ch(&mut model, 'q'), [Command::Quit]);
    }

    #[test]
    fn esc_never_sets_quit() {
        for (name, mut model) in every_state() {
            for _ in 0..3 {
                code(&mut model, KeyCode::Esc);
                assert!(!model.quit(), "{name}");
            }
        }
    }

    #[test]
    fn a_key_with_an_unused_modifier_does_nothing_and_changes_nothing() {
        for (name, mut model) in every_state() {
            let before = snapshot(&model);
            for event in [
                with(KeyCode::Char('j'), KeyModifiers::CONTROL),
                with(KeyCode::Char('x'), KeyModifiers::ALT),
                with(KeyCode::Char('q'), KeyModifiers::ALT),
                with(KeyCode::Enter, KeyModifiers::CONTROL),
            ] {
                assert_eq!(handle(&mut model, event), [], "{name}");
                assert_eq!(snapshot(&model), before, "{name}");
            }
        }
    }

    #[test]
    fn only_a_press_counts() {
        let mut model = opened(&["a", "b"]);
        for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
            let mut event = key(KeyCode::Char('q'));
            event.kind = kind;
            assert_eq!(handle(&mut model, event), []);
            let mut event = key(KeyCode::Char('j'));
            event.kind = kind;
            assert_eq!(handle(&mut model, event), []);
        }
        assert!(!model.quit());
        assert_eq!(model.selected_stack(), 0);
    }

    #[test]
    fn the_workbench_keys_switch_open_help_clear_the_error_fold_the_pane_and_move_the_focus() {
        let mut model = opened(&["a"]);
        assert_eq!(model.workbench(), Workbench::Services);
        ch(&mut model, '1');
        assert_eq!(model.workbench(), Workbench::Devices);
        ch(&mut model, '2');
        assert_eq!(model.workbench(), Workbench::Services);
        let mut book = book_model();
        ch(&mut book, '1');
        ch(&mut book, '3');
        assert_eq!(book.workbench(), Workbench::Lab);

        assert_eq!(model.focus(), Focus::List);
        code(&mut model, KeyCode::Right);
        assert_eq!(model.focus(), Focus::Tabs);
        code(&mut model, KeyCode::Left);
        assert_eq!(model.focus(), Focus::List);

        assert!(!model.run_pane());
        ch(&mut model, 'o');
        assert!(model.run_pane());
        ch(&mut model, 'o');
        assert!(!model.run_pane());

        assert_eq!(ch(&mut model, 'r'), [Command::Refresh]);

        model.apply(Update::Stopped("ps".to_string()));
        ch(&mut model, 'x');
        assert_eq!(model.error(), None);

        assert_eq!(ch(&mut model, '?'), []);
        assert!(model.help());
    }

    #[test]
    fn with_the_help_open_only_question_mark_and_esc_close_it() {
        for closer in [KeyCode::Char('?'), KeyCode::Esc] {
            let mut model = opened(&["a", "b"]);
            ch(&mut model, '?');
            ch(&mut model, '?');
            for ignored in ['j', '1', 'o', 'r', 'x', 'l', '/'] {
                assert_eq!(ch(&mut model, ignored), [], "{ignored}");
            }
            code(&mut model, KeyCode::Enter);
            code(&mut model, KeyCode::Tab);
            assert!(model.help());
            assert_eq!(model.selected_stack(), 0);
            assert_eq!(model.workbench(), Workbench::Services);
            assert!(!model.run_pane());
            assert_eq!(model.focus(), Focus::List);
            assert_eq!(code(&mut model, closer), []);
            assert!(!model.help());
        }
    }

    #[test]
    fn esc_closes_the_pane_then_the_question_then_moves_to_the_list() {
        let mut model = opened(&["a"]);
        ch(&mut model, 'o');
        ch(&mut model, '3');
        ch(&mut model, '2');
        code(&mut model, KeyCode::Enter);
        code(&mut model, KeyCode::Esc);
        assert!(!model.run_pane());
        assert_eq!(model.focus(), Focus::Tabs);
        code(&mut model, KeyCode::Esc);
        assert_eq!(model.focus(), Focus::List);

        let mut model = sonda_tab();
        ch(&mut model, 'n');
        assert_eq!(model.sonda().prompt(), &Prompt::Path(String::new()));
        assert_eq!(code(&mut model, KeyCode::Esc), []);
        assert_eq!(model.sonda().prompt(), &Prompt::None);
        assert_eq!(model.focus(), Focus::Tabs);
        code(&mut model, KeyCode::Esc);
        assert_eq!(model.focus(), Focus::List);
    }

    #[test]
    fn the_chooser_moves_over_the_stacks_and_enter_asks_for_the_row() {
        let mut model = chooser(&["a", "b"]);
        assert!(model.chooser());
        assert_eq!(ch(&mut model, 'k'), []);
        assert_eq!(model.selected_stack(), 0);
        ch(&mut model, 'j');
        code(&mut model, KeyCode::Down);
        code(&mut model, KeyCode::Down);
        assert_eq!(model.selected_stack(), 1);
        code(&mut model, KeyCode::Up);
        assert_eq!(model.selected_stack(), 0);
        ch(&mut model, 'j');
        assert_eq!(model.selected_stack(), 1);
        for ignored in ['1', '2', '3', '?', 'o', 'r', 'x', 'h'] {
            assert_eq!(ch(&mut model, ignored), [], "{ignored}");
        }
        assert_eq!(code(&mut model, KeyCode::Esc), []);
        assert_eq!(code(&mut model, KeyCode::Tab), []);
        assert!(model.chooser());
        assert!(!model.help());
        assert_eq!(model.selected_stack(), 1);

        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(model.take_pick(), Some(1));
        assert_eq!(model.selected_stack(), 1);
        assert_eq!(model.stacks().len(), 2);
    }

    #[test]
    fn the_chooser_sonda_row_is_a_stack_of_the_list_and_enter_asks_for_it() {
        let sonda = Stack {
            env: [("SONDA_SERVER_URL".to_string(), "http://s:9".to_string())]
                .into_iter()
                .collect(),
            ..sonda_stack()
        };
        let mut model = Model::new(start(vec![stack("a", &[]), sonda]));
        assert_eq!(model.sonda_address(1), "http://s:9");
        ch(&mut model, 'j');
        assert_eq!(model.selected_stack(), 1);
        ch(&mut model, 'j');
        assert_eq!(model.selected_stack(), 1);

        assert_eq!(code(&mut model, KeyCode::Enter), []);

        assert_eq!(model.take_pick(), Some(1));
        assert_eq!(model.stacks().len(), 2);
        assert_eq!(model.stacks()[0].name, "a");
        assert_eq!(model.stacks()[1].kind, StackKind::Sonda);
    }

    #[test]
    fn the_model_never_adds_a_stack_and_enter_in_an_empty_chooser_does_nothing() {
        let mut model = Model::new(start(Vec::new()));
        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert!(model.chooser());
        assert_eq!(model.stacks(), []);

        let model = Model::new(Start {
            chooser: false,
            ..start(Vec::new())
        });
        assert_eq!(model.stacks(), []);
    }

    #[test]
    fn the_lab_workbench_acts_on_its_own_keys_and_the_global_keys_only() {
        let mut model = book_model();
        let before = snapshot(&model);
        for ignored in ['n', '/', 'f', '[', ']', 'u', 'd', 'm'] {
            assert_eq!(ch(&mut model, ignored), [], "{ignored}");
        }
        assert_eq!(ch(&mut model, 'v'), []);
        assert_eq!(snapshot(&model), before);
        assert_eq!(model.selected_chapter(), Some(0));
        assert_eq!(model.question(), None);
        assert_eq!(
            model.notice(),
            Some("v switches the view of the Config tab")
        );
        assert_eq!(ch(&mut model, 'r'), [Command::Refresh]);
        ch(&mut model, 'o');
        assert!(model.run_pane());
        ch(&mut model, '2');
        assert_eq!(model.workbench(), Workbench::Services);
    }

    #[test]
    fn three_opens_the_lab_workbench_only_in_a_book_lab() {
        let mut model = opened(&["a"]);
        assert_eq!(ch(&mut model, '3'), []);
        assert_eq!(model.workbench(), Workbench::Observability);

        let mut model = devices_model(environment_located("infrahub"));
        assert_eq!(ch(&mut model, '3'), [Command::OpenTab(Tab::Overview)]);
        assert_eq!(model.workbench(), Workbench::Observability);

        let mut model = book_model();
        ch(&mut model, '2');
        ch(&mut model, '3');
        assert_eq!(model.workbench(), Workbench::Lab);
    }

    fn workbenches_after(mut model: Model, keys: &str) -> Vec<Workbench> {
        keys.chars()
            .map(|key| {
                ch(&mut model, key);
                model.workbench()
            })
            .collect()
    }

    #[test]
    fn in_an_environment_one_two_and_three_open_devices_services_and_observability_and_four_does_nothing(
    ) {
        let model = devices_model(environment_located("infrahub"));
        assert_eq!(
            workbenches_after(model, "23143"),
            [
                Workbench::Services,
                Workbench::Observability,
                Workbench::Devices,
                Workbench::Devices,
                Workbench::Observability
            ]
        );
    }

    #[test]
    fn in_a_book_lab_one_to_four_open_devices_services_lab_and_observability() {
        assert_eq!(
            workbenches_after(book_model(), "123454"),
            [
                Workbench::Devices,
                Workbench::Services,
                Workbench::Lab,
                Workbench::Observability,
                Workbench::Observability,
                Workbench::Observability
            ]
        );
    }

    #[test]
    fn in_a_project_lab_one_to_four_open_devices_services_lab_and_observability() {
        let model = lab_model("project-two-node", "project-two-node/expected/lab_vars.yml");
        assert!(matches!(model.located().unwrap().kind, Kind::LabcliLab));
        assert_eq!(
            workbenches_after(model, "23143"),
            [
                Workbench::Services,
                Workbench::Lab,
                Workbench::Devices,
                Workbench::Observability,
                Workbench::Lab
            ]
        );
    }

    fn observability_model(alerts: Vec<Alert>) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Alerts(Ok(alerts)));
        ch(&mut model, '3');
        model
    }

    fn three_alerts() -> Vec<Alert> {
        vec![
            alert("srl1", "BgpSessionNotUp", "2026-11-09T13:53:32Z"),
            alert("srl2", "BgpSessionNotUp", "2026-11-09T13:52:32Z"),
            alert("srl2", "InterfaceDown", "2026-11-09T13:51:32Z"),
        ]
    }

    #[test]
    fn minus_and_plus_change_the_window_in_every_view_of_the_observability_workbench() {
        let mut model = observability_model(Vec::new());

        for view in [Tab::Alerts, Tab::Logs, Tab::Metrics] {
            assert_eq!(model.tab(), view);
            assert_eq!(ch(&mut model, '-'), [Command::Window(15)]);
            assert_eq!(model.window(), 15);
            assert_eq!(ch(&mut model, '+'), [Command::Window(30)]);
            ch(&mut model, ']');
        }
        for _ in 0..12 {
            ch(&mut model, '+');
        }
        assert_eq!(model.window(), WINDOW_MAX);
    }

    fn silence(state: &str) -> Silence {
        Silence {
            id: state.to_string(),
            state: state.to_string(),
            starts_at: String::new(),
            ends_at: String::new(),
            matchers: Vec::new(),
            created_by: String::new(),
            comment: String::new(),
        }
    }

    #[test]
    fn each_silences_update_adds_the_count_of_active_silences_to_the_history() {
        let mut model = observability_model(Vec::new());
        let key = Key::Environment(Series::Silences);
        let at = |seconds: u64| UNIX_EPOCH + Duration::from_secs(seconds);

        model.tick(Instant::now(), at(1_793_960_400), (80, 24));
        model.apply(Update::Silences(Ok(vec![
            silence("active"),
            silence("expired"),
            silence("active"),
        ])));
        model.tick(Instant::now(), at(1_793_960_430), (80, 24));
        model.apply(Update::Silences(Ok(vec![silence("pending")])));

        assert_eq!(model.silences(), [silence("pending")]);
        assert_eq!(model.history().last(&key), Some(0.0));
        assert_eq!(
            model.history().buckets(&key, 1_793_960_430, 1, 4),
            [None, None, Some(2.0), Some(0.0)]
        );
    }

    #[test]
    fn a_history_update_fills_its_keys_and_drops_the_points_older_than_the_window() {
        let mut model = observability_model(Vec::new());
        let now = 1_793_960_400;
        model.tick(
            Instant::now(),
            UNIX_EPOCH + Duration::from_secs(now as u64),
            (80, 24),
        );
        let up = Key::Device("srl1".to_string(), Series::InterfacesUp);
        let firing = Key::Environment(Series::Firing);

        model.apply(Update::History(Ok(vec![
            (up.clone(), vec![(now - 31 * 60, 9.0), (now - 60, 3.0)]),
            (firing.clone(), vec![(now, 0.0)]),
        ])));

        assert_eq!(model.history().last(&up), Some(3.0));
        assert_eq!(model.history().last(&firing), Some(0.0));
        assert_eq!(
            model
                .history()
                .buckets(&up, now, 60, 2)
                .iter()
                .flatten()
                .count(),
            1
        );
    }

    #[test]
    fn the_alert_filter_keeps_the_alerts_whose_words_hold_the_typed_text_and_reads_q_as_a_letter() {
        let mut model = observability_model(three_alerts());

        ch(&mut model, '/');
        assert!(model.typing());
        assert_eq!(ch(&mut model, 'q'), []);
        code(&mut model, KeyCode::Backspace);
        typed(&mut model, "SRL2");
        assert_eq!(model.typed_filter(), Some("SRL2"));
        code(&mut model, KeyCode::Enter);

        assert!(!model.quit());
        assert!(!model.typing());
        assert_eq!(model.workbench(), Workbench::Observability);
        assert_eq!(model.visible_alerts(), [1, 2]);
    }

    #[test]
    fn the_selected_alert_stays_selected_across_a_failed_poll_and_a_newer_alert() {
        let mut model = observability_model(three_alerts());
        ch(&mut model, 'j');
        let chosen = model.selected_alert().unwrap().labels.clone();

        model.apply(Update::Alerts(Err("refused".to_string())));
        let mut list = three_alerts();
        list.push(alert("srl3", "InterfaceDown", "2026-11-09T13:54:32Z"));
        model.apply(Update::Alerts(Ok(list)));

        assert_eq!(model.selected_alert().unwrap().labels, chosen);
    }

    #[test]
    fn the_selected_alert_stays_on_the_shown_row_when_the_filter_hid_the_old_one_and_a_newer_alert_arrives(
    ) {
        let mut model = observability_model(three_alerts());
        ch(&mut model, 'k');
        assert_eq!(model.selected_alert().unwrap().labels["device"], "srl1");
        ch(&mut model, '/');
        typed(&mut model, "srl2");
        code(&mut model, KeyCode::Enter);
        let shown = model.selected_alert().unwrap().labels.clone();
        assert_eq!(shown["device"], "srl2");

        let mut list = three_alerts();
        list.push(alert("srl2", "LinkFlap", "2026-11-09T13:54:32Z"));
        model.apply(Update::Alerts(Ok(list)));

        assert_eq!(model.visible_alerts(), [0, 2, 3]);
        assert_eq!(model.selected_alert().unwrap().labels, shown);
    }

    fn selected_words(model: &Model) -> Option<[String; 2]> {
        model
            .selected_alert()
            .map(|alert| ["device", "alertname"].map(|name| alert.labels[name].clone()))
    }

    fn alert_words(device: &str, name: &str) -> Option<[String; 2]> {
        Some([device.to_string(), name.to_string()])
    }

    #[test]
    fn k_on_the_first_shown_alert_and_j_on_the_last_keep_the_selected_alert() {
        let mut model = observability_model(three_alerts());
        let labels = |model: &Model| model.selected_alert().map(|alert| alert.labels.clone());

        ch(&mut model, 'k');
        let first_row = model.selected_alert_row();
        let first = labels(&model);
        ch(&mut model, 'k');
        let after_k = labels(&model);
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        let last_row = model.selected_alert_row();
        let last = labels(&model);
        ch(&mut model, 'j');
        let after_j = labels(&model);

        assert_eq!(first_row, Some(0));
        assert_eq!(after_k, first);
        assert_eq!(last_row, Some(2));
        assert_eq!(after_j, last);
    }

    #[test]
    fn when_the_selected_alert_leaves_the_list_the_first_shown_alert_is_selected() {
        let mut model = observability_model(three_alerts());
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        assert_eq!(selected_words(&model), alert_words("srl2", "InterfaceDown"));

        let mut list = three_alerts();
        list.remove(2);
        model.apply(Update::Alerts(Ok(list)));

        assert_eq!(
            selected_words(&model),
            alert_words("srl1", "BgpSessionNotUp")
        );
    }

    #[test]
    fn the_alert_shown_as_selected_under_a_filter_stays_selected_after_the_filter_is_cleared() {
        let mut model = observability_model(three_alerts());
        ch(&mut model, 'k');
        assert_eq!(
            selected_words(&model),
            alert_words("srl1", "BgpSessionNotUp")
        );

        ch(&mut model, '/');
        typed(&mut model, "srl2");
        code(&mut model, KeyCode::Enter);
        let under_the_filter = selected_words(&model);
        ch(&mut model, '/');
        code(&mut model, KeyCode::Esc);

        assert_eq!(under_the_filter, alert_words("srl2", "BgpSessionNotUp"));
        assert_eq!(model.visible_alerts(), [0, 1, 2]);
        assert_eq!(selected_words(&model), under_the_filter);
    }

    #[test]
    fn when_the_stack_comes_back_with_the_same_alerts_the_same_alert_is_selected_again() {
        let mut model = observability_model(three_alerts());
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        assert_eq!(selected_words(&model), alert_words("srl2", "InterfaceDown"));
        let names: Vec<&str> = SERVICES.iter().map(|row| row.compose).collect();

        model.apply(Update::Services(0, defined(&names), Ok(Vec::new())));
        let while_down = (model.reach(status::Service::Alerts), selected_words(&model));
        model.apply(every_service_up(0));
        model.apply(Update::Alerts(Ok(three_alerts())));

        assert_eq!(while_down, (Reach::StackDown, None));
        assert_eq!(selected_words(&model), alert_words("srl2", "InterfaceDown"));
    }

    #[test]
    fn an_alert_nobody_chose_stays_marked_when_a_newer_alert_arrives_at_the_top() {
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, '3');
        assert_eq!(model.selected_alert_row(), Some(0));

        model.apply(Update::Alerts(Ok(vec![
            alert("srl2", "BgpSessionNotUp", "2026-11-09T13:53:32Z"),
            alert("srl1", "LinkFlap", "2026-11-09T13:54:32Z"),
        ])));

        assert_eq!(model.selected_alert_row(), Some(1));
        assert_eq!(
            selected_words(&model),
            alert_words("srl2", "BgpSessionNotUp")
        );
    }

    fn opened_after_a_newer_alert_arrived_on_the_devices_workbench() -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Alerts(Ok(vec![
            alert("srl2", "BgpSessionNotUp", "2026-11-09T13:53:32Z"),
            alert("srl1", "LinkFlap", "2026-11-09T13:54:32Z"),
        ])));
        ch(&mut model, '3');
        model
    }

    fn assert_enter_opens_srl1_on_a_drawn_row(mut model: Model) {
        code(&mut model, KeyCode::Enter);

        assert_eq!(model.workbench(), Workbench::Devices);
        assert_eq!(model.device_filter.text, None);
        let Cursor::Device(index) = model.cursor else {
            panic!("the cursor is not on a device");
        };
        assert_eq!(model.devices[index].name, "srl1");
        assert!(model.visible_devices().contains(&index));
    }

    #[test]
    fn enter_on_an_alert_clears_a_devices_filter_that_hides_the_device() {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Alerts(Ok(three_alerts())));
        ch(&mut model, '/');
        for typed in "srl2".chars() {
            ch(&mut model, typed);
        }
        code(&mut model, KeyCode::Enter);
        assert_eq!(model.device_filter.text.as_deref(), Some("srl2"));
        ch(&mut model, '3');

        assert_enter_opens_srl1_on_a_drawn_row(model);
    }

    #[test]
    fn enter_on_an_alert_without_a_devices_filter_opens_the_device_as_before() {
        assert_enter_opens_srl1_on_a_drawn_row(observability_model(three_alerts()));
    }

    #[test]
    fn the_first_opening_marks_the_newest_alert_of_those_that_arrived_before() {
        let model = opened_after_a_newer_alert_arrived_on_the_devices_workbench();

        assert_eq!(model.selected_alert_row(), Some(0));
        assert_eq!(selected_words(&model), alert_words("srl1", "LinkFlap"));
    }

    #[test]
    fn after_the_first_opening_the_marker_stays_on_its_alert_when_a_newer_alert_arrives() {
        let mut model = opened_after_a_newer_alert_arrived_on_the_devices_workbench();

        model.apply(Update::Alerts(Ok(vec![
            alert("srl2", "BgpSessionNotUp", "2026-11-09T13:53:32Z"),
            alert("srl1", "LinkFlap", "2026-11-09T13:54:32Z"),
            alert("srl3", "InterfaceDown", "2026-11-09T13:55:32Z"),
        ])));

        assert_eq!(model.selected_alert_row(), Some(1));
        assert_eq!(selected_words(&model), alert_words("srl1", "LinkFlap"));
    }

    #[test]
    fn the_alert_marked_before_enter_is_marked_on_the_way_back_after_a_newer_alert_arrived() {
        let mut model = observability_model(three_alerts());
        ch(&mut model, 'j');
        let chosen = selected_words(&model);
        code(&mut model, KeyCode::Enter);
        assert_eq!(model.workbench(), Workbench::Devices);

        let mut list = three_alerts();
        list.push(alert("srl3", "LinkFlap", "2026-11-09T13:54:32Z"));
        model.apply(Update::Alerts(Ok(list)));
        ch(&mut model, '3');

        assert_eq!(chosen, alert_words("srl2", "BgpSessionNotUp"));
        assert_eq!(model.selected_alert_row(), Some(2));
        assert_eq!(selected_words(&model), chosen);
    }

    #[test]
    fn an_alert_that_ended_while_another_workbench_was_open_gives_the_top_on_the_way_back() {
        let mut model = observability_model(three_alerts());
        ch(&mut model, 'k');
        ch(&mut model, 'j');
        assert_eq!(
            selected_words(&model),
            alert_words("srl2", "BgpSessionNotUp")
        );
        ch(&mut model, '1');

        let mut list = three_alerts();
        list.remove(1);
        model.apply(Update::Alerts(Ok(list.clone())));
        list.push(alert("srl3", "LinkFlap", "2026-11-09T13:54:32Z"));
        model.apply(Update::Alerts(Ok(list)));
        ch(&mut model, '3');

        assert_eq!(model.selected_alert_row(), Some(0));
        assert_eq!(selected_words(&model), alert_words("srl3", "LinkFlap"));
    }

    #[test]
    fn o_in_the_observability_workbench_keeps_the_focus_on_the_run_pane_only_while_it_is_drawn() {
        let mut model = observability_model(three_alerts());

        code(&mut model, KeyCode::Tab);
        assert_eq!(model.focus(), Focus::List);
        ch(&mut model, 'o');
        model.set_run_view(None);
        assert_eq!(model.focus(), Focus::List);
        ch(&mut model, 'o');
        model.set_run_view(measured(0, 0));
        assert_eq!(model.focus(), Focus::Run);
        ch(&mut model, 'o');
        assert_eq!(model.focus(), Focus::List);
    }

    #[test]
    fn enter_on_an_alert_of_a_device_of_the_lab_opens_that_device_on_its_timeline_and_on_another_does_nothing(
    ) {
        let mut model = observability_model(three_alerts());
        ch(&mut model, 'j');

        assert_eq!(
            code(&mut model, KeyCode::Enter),
            [
                Command::SelectDevice("srl2".to_string()),
                Command::OpenTab(Tab::Timeline)
            ]
        );
        assert_eq!(model.workbench(), Workbench::Devices);
        assert_eq!(model.selected_device().unwrap().name, "srl2");
        assert_eq!(model.cursor(), Cursor::Device(1));
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Timeline));

        let mut without_device = alert("srl1", "BgpSessionNotUp", "2026-11-09T13:53:32Z");
        without_device.labels.remove("device");
        let elsewhere = alert(
            "nobs-t-elsewhere",
            "BgpSessionNotUp",
            "2026-11-09T13:53:32Z",
        );
        for lone in [without_device, elsewhere] {
            let mut model = observability_model(vec![lone]);
            let before = snapshot(&model);

            assert_eq!(code(&mut model, KeyCode::Enter), []);

            assert_eq!(snapshot(&model), before);
            assert_eq!(model.selected_device().unwrap().name, "srl1");
        }
    }

    fn switched(service: &str) -> [Command; 2] {
        [
            Command::CloseLogs,
            Command::OpenLogs {
                stack: 0,
                service: service.to_string(),
            },
        ]
    }

    #[test]
    fn the_scenarios_tab_is_only_on_the_simulator_and_an_external_service_has_no_logs_tab() {
        let mut model = opened(&["a"]);
        with_services(&mut model, &["grafana", "sonda-server"]);
        assert_eq!(model.service_tabs(), [Tab::Overview, Tab::Logs]);
        ch(&mut model, 'j');
        assert_eq!(model.service_tabs(), [Tab::Overview, Tab::Logs, Tab::Sonda]);

        let mut environment = environment_located("infrahub").environment();
        environment.services.host = Host::External;
        let external = Stack {
            environment: Some(environment),
            ..stack("ext", &[])
        };
        let mut model = opened_among(vec![external]);
        let rows = vec![row("prometheus", EXTERNAL), row("sonda-server", EXTERNAL)];
        let asked = model.apply(listing(0, Ok(rows)));
        assert!(!asked
            .iter()
            .any(|command| matches!(command, Command::OpenLogs { .. })));
        assert_eq!(model.service_tabs(), [Tab::Overview]);
        ch(&mut model, 'j');
        assert_eq!(model.service_tabs(), [Tab::Overview, Tab::Sonda]);
        assert!(!model.logs_open());
    }

    #[test]
    fn the_list_keys_move_over_the_services_and_the_one_logs_poller_follows_the_selection() {
        let mut model = opened(&["a", "b", "c"]);
        with_services(&mut model, &["grafana", "loki", "sonda"]);
        assert_eq!(ch(&mut model, 'k'), []);
        assert!(model.title_row());
        assert_eq!(ch(&mut model, 'j'), []);
        assert!(!model.title_row());
        assert_eq!(ch(&mut model, 'j'), switched("loki"));
        assert_eq!(code(&mut model, KeyCode::Down), switched("sonda"));
        assert_eq!(ch(&mut model, 'j'), []);
        assert_eq!(model.selected_service(), 2);
        assert_eq!(code(&mut model, KeyCode::Up), switched("loki"));
        assert_eq!(ch(&mut model, 'k'), switched("grafana"));
        assert_eq!((model.selected_service(), model.selected_stack()), (0, 0));
        assert_eq!(model.focus(), Focus::List);

        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Overview));
        code(&mut model, KeyCode::Esc);

        ch(&mut model, 'l');
        assert_eq!(ch(&mut model, 'l'), []);
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(model.focus(), Focus::Tabs);
        assert_eq!(model.logs().unwrap().0, "grafana");
    }

    #[test]
    fn typing_a_filter_takes_every_character_and_backspace_enter_keeps_and_esc_clears() {
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, '/');
        assert!(model.typing());
        assert_eq!(model.typed_filter(), Some(""));
        typed(&mut model, "x1j?");
        code(&mut model, KeyCode::Tab);
        code(&mut model, KeyCode::Down);
        code(&mut model, KeyCode::Backspace);
        assert_eq!(model.typed_filter(), Some("x1j"));
        assert_eq!(model.workbench(), Workbench::Devices);
        assert_eq!(model.focus(), Focus::List);
        assert_eq!(model.selected_stack(), 0);
        assert!(!model.help());

        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert!(!model.typing());
        assert!(model.visible_devices().is_empty());

        ch(&mut model, '/');
        assert!(model.typing());
        assert_eq!(model.typed_filter(), Some("x1j"));
        code(&mut model, KeyCode::Esc);
        assert!(!model.typing());
        assert_eq!(model.visible_devices(), [0, 1]);
    }

    #[test]
    fn the_overview_keys_move_over_the_services_change_the_tab_and_open_the_logs() {
        let mut model = opened(&["a"]);
        with_services(&mut model, &["grafana", "loki", "sonda"]);
        code(&mut model, KeyCode::Enter);
        assert_eq!(ch(&mut model, 'k'), []);
        assert_eq!(ch(&mut model, 'j'), switched("loki"));
        code(&mut model, KeyCode::Down);
        assert_eq!(ch(&mut model, 'j'), []);
        assert_eq!(model.selected_service(), 2);
        code(&mut model, KeyCode::Up);
        assert_eq!(model.selected_service(), 1);

        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(model.tab(), Tab::Logs);
        let (service, lines, following, scroll) = model.logs().unwrap();
        assert_eq!(
            (service, lines, following, scroll),
            ("loki", vec![], true, 0)
        );

        assert_eq!(ch(&mut model, ']'), []);
        assert_eq!(model.tab(), Tab::Overview);
        assert_eq!(model.logs().unwrap().0, "loki");
        assert_eq!(ch(&mut model, ']'), []);
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(ch(&mut model, '['), []);
        assert_eq!(model.tab(), Tab::Overview);
    }

    #[test]
    fn the_sonda_tab_keys_keep_their_slice_22_meaning() {
        let mut model = sonda_tab();
        assert_eq!(model.tab(), Tab::Sonda);
        sonda_rows(&mut model);

        assert_eq!(
            ch(&mut model, 'j'),
            [Command::Sonda(data::Command::Select("b2".to_string()))]
        );
        assert_eq!(
            ch(&mut model, 'r'),
            [Command::Sonda(data::Command::Refresh)]
        );
        assert_eq!(ch(&mut model, 'd'), []);
        assert_eq!(model.sonda().prompt(), &Prompt::Delete("b2".to_string()));
        assert_eq!(
            ch(&mut model, 'y'),
            [Command::Sonda(data::Command::Delete(
                "b2".to_string(),
                granted()
            ))]
        );

        ch(&mut model, 'n');
        typed(&mut model, "a1x.ymlo");
        code(&mut model, KeyCode::Backspace);
        assert_eq!(model.sonda().prompt(), &Prompt::Path("a1x.yml".to_string()));
        assert_eq!(
            code(&mut model, KeyCode::Enter),
            [Command::Sonda(data::Command::Load(
                "a1x.yml".to_string(),
                granted()
            ))]
        );
        assert!(!model.quit());
        assert_eq!(model.focus(), Focus::Tabs);
    }

    #[test]
    fn a_stack_gives_its_state_text() {
        assert_eq!(StackState::Unknown.text(), "?");
        assert_eq!(StackState::Failed.text(), "?");
        assert_eq!(
            StackState::Up {
                running: 7,
                total: 7
            }
            .text(),
            "up 7/7"
        );
        assert_eq!(StackState::Down { total: 0 }.text(), "down 0/0");
        assert_eq!(StackState::Down { total: 3 }.text(), "down 0/3");
    }

    #[test]
    fn services_rows_give_the_stack_state_text() {
        let mut model = opened(&["autocon5"]);
        let seven: Vec<lab::Service> = (0..7).map(|n| row(&format!("s{n}"), "running")).collect();
        model.apply(listing(0, Ok(seven)));
        assert_eq!(model.stack_state(0).text(), "up 7/7");

        let defined_seven = defined(&["s0", "s1", "s2", "s3", "s4", "s5", "s6"]);
        model.apply(Update::Services(0, defined_seven, Ok(vec![])));
        assert_eq!(model.stack_state(0).text(), "down 0/7");

        let three = [("a", "exited"), ("b", "exited"), ("c", "created")]
            .iter()
            .map(|(name, state)| row(name, state))
            .collect();
        model.apply(listing(0, Ok(three)));
        assert_eq!(model.stack_state(0).text(), "down 0/3");

        model.apply(listing(
            0,
            Ok(vec![row("a", "running"), row("b", "exited")]),
        ));
        assert_eq!(model.stack_state(0).text(), "up 1/2");
    }

    #[test]
    fn the_running_number_counts_defined_services_never_containers() {
        let mut model = opened(&["autocon5"]);
        let twice_and_old = vec![
            row("a", "running"),
            row("a", "running"),
            row("old", "running"),
        ];
        model.apply(Update::Services(0, defined(&["a"]), Ok(twice_and_old)));
        assert_eq!(model.stack_state(0).text(), "up 1/1");

        let exited_and_running = vec![row("a", "exited"), row("a", "running")];
        model.apply(Update::Services(
            0,
            defined(&["a", "b"]),
            Ok(exited_and_running),
        ));
        assert_eq!(model.stack_state(0).text(), "up 1/2");
    }

    #[test]
    fn the_table_keeps_every_listed_container_and_adds_each_defined_service_without_one() {
        let mut model = opened(&["autocon5"]);
        model.apply(Update::Services(
            0,
            defined(&["alertmanager", "grafana", "prometheus"]),
            Ok(vec![row("grafana", "running"), row("old", "running")]),
        ));

        let rows: Vec<(&str, &str)> = model
            .services()
            .iter()
            .map(|service| (service.name.as_str(), service.state.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("grafana", "running"),
                ("old", "running"),
                ("alertmanager", "—"),
                ("prometheus", "—")
            ]
        );
    }

    #[test]
    fn a_defined_service_without_a_container_shows_no_health() {
        let mut model = opened(&["autocon5"]);
        model.apply(Update::Health(0, vec![health("grafana", "down")]));
        model.apply(Update::Services(0, defined(&["grafana"]), Ok(Vec::new())));

        let service = &model.services()[0];
        assert_eq!(
            (service.name.as_str(), service.state.as_str()),
            ("grafana", "—")
        );
        assert_eq!(service.health, None);
    }

    #[test]
    fn a_stopped_container_shows_no_health_and_a_running_one_the_probe_s_answer() {
        let mut model = opened(&["autocon5"]);
        let probed = vec![health("grafana", "down"), health("loki", "ok")];
        let listed = vec![row("grafana", "exited"), row("loki", "running")];

        model.apply(Update::Health(0, probed.clone()));
        model.apply(listing(0, Ok(listed)));
        let before: Vec<Option<&str>> = model
            .services()
            .iter()
            .map(|service| service.health.as_deref())
            .collect();
        assert_eq!(before, [None, Some("ok")]);

        model.apply(Update::Health(0, probed));
        let after: Vec<Option<&str>> = model
            .services()
            .iter()
            .map(|service| service.health.as_deref())
            .collect();
        assert_eq!(after, [None, Some("ok")]);
    }

    #[test]
    fn a_failed_ps_gives_a_question_mark_the_error_and_keeps_the_last_services() {
        let mut model = opened(&["autocon5"]);
        with_services(&mut model, &["grafana"]);
        model.apply(listing(0, Err("exit 1".to_string())));

        assert_eq!(model.stack_state(0).text(), "?");
        let (source, text, _) = model.error().unwrap();
        assert_eq!((source, text), ("ps autocon5", "exit 1"));
        assert_eq!(model.services().len(), 1);
    }

    #[test]
    fn an_update_for_a_stack_that_is_not_selected_sets_only_its_state() {
        let mut model = opened(&["a", "b"]);
        model.apply(listing(1, Ok(vec![row("x", "running")])));
        assert_eq!(model.stack_state(1).text(), "up 1/1");
        assert_eq!(model.services(), []);
    }

    fn readable(name: &str, title: &str, folder: PathBuf) -> Found {
        Found::Readable {
            name: name.to_string(),
            title: title.to_string(),
            folder,
        }
    }

    #[test]
    fn the_book_lab_gives_one_stack_per_chapter_then_the_environments() {
        let dir = fixture("book-lab");
        let located = locate(&dir, Some(&dir)).unwrap();
        let one = fixture("env-one");

        let stacks = stacks(Some(&located), vec![readable("one", "One", one.clone())]).unwrap();

        let names: Vec<&str> = stacks.iter().map(|stack| stack.name.as_str()).collect();
        assert_eq!(names, ["ch1", "ch2", "one"]);
        assert_eq!(stacks[2].kind, StackKind::Environment);
        assert_eq!(stacks[2].path, one);
        assert_eq!(stacks[2].project.as_deref(), Some("nobs-t-one"));
        for (stack, chapter) in stacks.iter().zip(["ch1", "ch2"]) {
            assert_eq!(stack.kind, StackKind::BookLab);
            assert_eq!(stack.path, dir);
            assert_eq!(
                stack.compose,
                dir.join(format!("chapters/{chapter}/docker-compose.yml"))
            );
            assert_eq!(stack.project.as_deref(), Some("netobs"));
        }
    }

    #[test]
    fn environments_become_environment_stacks_in_the_given_order() {
        let one = fixture("env-one");
        let bare = fixture("book-lab");

        let stacks = stacks(
            None,
            vec![
                readable("b", "B", bare.clone()),
                readable("a", "A", one.clone()),
            ],
        )
        .unwrap();

        assert_eq!(stacks.len(), 2);
        assert_eq!(stacks[0].name, "b");
        assert_eq!(stacks[1].name, "a");
        assert!(stacks
            .iter()
            .all(|stack| stack.kind == StackKind::Environment));
        assert_eq!(stacks[1].path, one);
        assert_eq!(stacks[1].compose, one.join("docker-compose.yml"));
        assert_eq!(stacks[1].project.as_deref(), Some("nobs-t-one"));
        assert_eq!(stacks[0].project, None);
        assert_eq!(stacks[1].env, read_env(&one).unwrap());
    }

    #[test]
    fn a_refused_environment_becomes_a_row_with_its_reason_and_its_env_is_not_read() {
        let old = Scratch::new("refused-env", "NOBS_T_KEY=nobs-t-not-a-secret\n");
        let book = fixture("book-lab");
        let located = locate(&book, Some(&book)).unwrap();
        for (lab, before) in [
            (None, &["one"][..]),
            (Some(&located), &["ch1", "ch2", "one"]),
        ] {
            let found = vec![
                readable("one", "One", fixture("env-one")),
                Found::Refused {
                    name: "old-lab".to_string(),
                    folder: old.0.clone(),
                    reason: REASON.to_string(),
                },
            ];

            let stacks = stacks(lab, found).unwrap();

            let names: Vec<&str> = stacks.iter().map(|stack| stack.name.as_str()).collect();
            assert_eq!(names, [before, &["old-lab"]].concat());
            let (refused, others) = stacks.split_last().unwrap();
            assert!(others.iter().all(|stack| stack.refused.is_none()));
            assert_eq!(refused.refused.as_deref(), Some(REASON));
            assert_eq!(refused.kind, StackKind::Environment);
            assert_eq!(refused.path, old.0);
            assert_eq!(refused.env, EnvPairs::default());
        }
    }

    #[test]
    fn a_refused_row_counts_nowhere_as_an_environment_with_services() {
        let refused = || refused_stack("old-lab");
        let set = || Urls {
            set: vec![status::Service::Metrics, status::Service::Sonda],
            ..Urls::defaults()
        };

        let mut alone = Model::new(Start {
            urls: set(),
            ..start(vec![refused(), sonda_stack()])
        });
        assert!(!alone.has(&[Need::EnvironmentStack]));
        assert!(!alone.has(&[Need::ComposeServices]));
        assert_eq!(alone.reach(status::Service::Metrics), Reach::NotInLab);
        assert_eq!(alone.ask_changes(), []);

        let lab = environment_located("infrahub");
        let own = Stack {
            path: lab.dir.clone(),
            ..stack("one", &[])
        };
        let mut model = devices_model_of(lab, vec![own, refused()]);
        ch(&mut model, '2');
        assert_eq!(model.workbench(), Workbench::Services);
        model.apply(listing(0, Ok(Vec::new())));
        assert_eq!(model.reach(status::Service::Metrics), Reach::NotInLab);
        assert!(!model.tab_line_shown());
        assert!(!model.has(&[Need::ComposeServices]));
    }

    #[test]
    fn the_cursor_on_a_refused_row_leaves_the_open_tab_and_its_logs() {
        let mut model = opened_among(vec![stack("one", &[]), refused_stack("old-lab")]);
        with_services(&mut model, &["loki"]);
        code(&mut model, KeyCode::Enter);
        ch(&mut model, ']');
        assert_eq!(model.tab(), Tab::Logs);

        let sent = [ch(&mut model, 'e'), ch(&mut model, 'j')].concat();
        code(&mut model, KeyCode::Esc);

        assert_eq!(sent, []);
        assert_eq!(model.tab(), Tab::Logs);
        assert!(model.logs_open());
    }

    #[test]
    fn the_cursor_on_a_refused_row_starts_nothing_from_an_open_external_environment() {
        let mut environment = environment_located("infrahub").environment();
        environment.services.host = Host::External;
        let external = Stack {
            environment: Some(environment),
            ..stack("ext", &[])
        };
        let mut model = opened_among(vec![external, refused_stack("old-lab")]);
        model.apply(listing(0, Ok(vec![row("prometheus", EXTERNAL)])));
        assert_eq!(model.workbench(), Workbench::Services);
        assert_eq!(model.services().len(), 1);
        assert!(!model.logs_open());

        let sent = [ch(&mut model, 'e'), ch(&mut model, 'j')].concat();

        assert_eq!(model.selected_stack(), 1);
        assert_eq!(sent, []);
        assert!(!model.logs_open());
    }

    #[test]
    fn an_answer_for_the_row_under_the_cursor_stays_out_of_the_open_environment() {
        let needs = |service: &str| BTreeMap::from([(service.to_string(), Vec::new())]);
        let logs = |index, text: &str| Update::Logs(index, "loki".to_string(), Ok(timed(&[text])));
        let seen = |model: &Model| {
            (
                model.services().to_vec(),
                shown(model),
                model.depends.clone(),
            )
        };
        let mut model = opened(&["one", "two"]);
        with_services(&mut model, &["loki"]);
        model.apply(Update::Health(0, vec![health("loki", "ok")]));
        model.apply(logs(0, "first"));
        model.apply(Update::Depends(0, Ok(needs("loki"))));
        let before = seen(&model);

        let mut sent = [ch(&mut model, 'e'), ch(&mut model, 'j')].concat();
        assert_eq!(model.selected_stack(), 1);
        for update in [
            listing(1, Ok(vec![row("grafana", RUNNING), row("loki", RUNNING)])),
            Update::Health(1, vec![health("loki", "down")]),
            logs(1, "other"),
            Update::Depends(1, Ok(needs("grafana"))),
        ] {
            sent.extend(model.apply(update));
        }

        assert_eq!(seen(&model), before);
        assert_eq!(sent, []);

        model.apply(Update::Health(0, vec![health("loki", "http 503")]));
        model.apply(listing(
            0,
            Ok(vec![row("loki", RUNNING), row("grafana", RUNNING)]),
        ));
        model.apply(logs(0, "second"));
        model.apply(Update::Depends(0, Ok(needs("sonda-server"))));
        let (services, lines, depends) = seen(&model);
        assert_eq!(services.len(), 2);
        assert_eq!(services[0].health.as_deref(), Some("http 503"));
        assert_eq!(lines, ["first", "second"]);
        assert_eq!(depends, Some(needs("sonda-server")));

        let mut environment = environment_located("infrahub").environment();
        environment.services.host = Host::External;
        let external = Stack {
            environment: Some(environment),
            ..stack("ext", &[])
        };
        let mut model = opened_among(vec![external, stack("two", &[])]);
        model.apply(listing(0, Ok(vec![row("prometheus", EXTERNAL)])));
        let sent = [ch(&mut model, 'e'), ch(&mut model, 'j')].concat();
        assert_eq!(sent, []);
        assert!(!model.logs_open());
    }

    #[test]
    fn an_error_of_another_row_shows_only_in_the_chooser() {
        let red = |model: &Model| {
            model
                .error()
                .map(|(source, text, _)| format!("{source}: {text}"))
        };
        let same_name = Stack {
            path: PathBuf::from("/elsewhere/one"),
            ..stack("one", &[])
        };
        for other in [stack("two", &[]), same_name] {
            let name = other.name.clone();
            for (update, line) in [
                (listing(1, Err("exit 1".to_string())), "ps"),
                (
                    Update::Services(1, Err("exit 1".to_string()), Ok(Vec::new())),
                    "config",
                ),
            ] {
                let line = format!("{line} {name}: exit 1");
                let mut model = opened_among(vec![stack("one", &[]), other.clone()]);
                model.apply(update);
                with_services(&mut model, &["loki"]);

                assert_eq!(red(&model), None, "{line}");
                assert!(!screen_text(&model).contains(&line), "{line}");
                ch(&mut model, 'x');
                ch(&mut model, 'e');
                assert_eq!(red(&model), Some(line.clone()));
                assert!(screen_text(&model).contains(&line), "{line}");

                code(&mut model, KeyCode::Esc);
                model.apply(listing(0, Err("exit 2".to_string())));
                assert_eq!(red(&model), Some("ps one: exit 2".to_string()));
                ch(&mut model, 'x');
                assert_eq!(red(&model), None, "{line}");
                ch(&mut model, 'e');
                assert_eq!(red(&model), Some(line));
                ch(&mut model, 'x');
                assert_eq!(red(&model), None);
            }
        }
    }

    #[test]
    fn a_row_of_another_folder_changes_no_mark_no_key_and_no_chapter_of_the_open_environment() {
        let book = fixture("book-lab");
        let located = locate(&book, Some(&book)).unwrap();
        let chapters = stacks(Some(&located), Vec::new()).unwrap();
        let others = [
            stack("other", &[("SONDA_SERVER_URL", "http://o:1")]),
            Stack {
                kind: StackKind::BookLab,
                ..stack("ch9", &[])
            },
        ];
        let seen = |model: &Model| {
            let reaches: Vec<Reach> = SERVICES
                .iter()
                .map(|row| model.reach(row.service))
                .collect();
            let had: Vec<bool> = SERVICES
                .iter()
                .map(|row| Need::Service(row.service))
                .chain([
                    Need::ComposeServices,
                    Need::EnvironmentStack,
                    Need::Chapters,
                ])
                .map(|need| model.has(&[need]))
                .collect();
            (
                reaches,
                had,
                model.chapters(),
                model.selected_chapter(),
                model.tab_line_shown(),
            )
        };
        let labs = [
            (
                opened_among as fn(Vec<Stack>) -> Model,
                vec![stack("one", &[])],
            ),
            (book_lab_with, chapters),
        ];
        for (open, own) in labs {
            let mut alone = open(own.clone());
            let mut among = open([own.clone(), others.to_vec()].concat());
            for model in [&mut alone, &mut among] {
                ch(model, '2');
                for index in 0..own.len() {
                    model.apply(listing(index, Ok(Vec::new())));
                }
            }
            for index in 0..others.len() {
                among.apply(every_service_up(own.len() + index));
            }

            assert_eq!(seen(&among), seen(&alone));
            assert_eq!(among.reach(status::Service::Metrics), Reach::NotInLab);
        }
    }

    #[test]
    fn a_b_and_t_never_act_on_a_refused_row_and_name_the_open_environment() {
        let up = ACTIONS.iter().find(|action| action.key == 'u').unwrap();
        let mut model = opened_among(vec![stack("one", &[]), refused_stack("old-lab")]);
        with_services(&mut model, &["loki"]);
        ch(&mut model, 'e');
        ch(&mut model, 'j');
        assert!(model.on_refused_row());
        assert_eq!(model.menu_words(up), "up: start every service of one");
        ch(&mut model, 'a');
        assert_eq!(menu_keys(&model), []);
        code(&mut model, KeyCode::Esc);

        let mut book = book_lab_with(vec![refused_stack("old-lab")]);
        ch(&mut book, '2');
        assert_eq!(book.menu_words(up), "up: start every service of book-lab");
        ch(&mut book, 'a');
        assert!(!screen_text(&book).contains("old-lab"));
        code(&mut book, KeyCode::Esc);

        for model in [&mut model, &mut book] {
            for key in ['b', 't'] {
                assert_eq!(ch(model, key), [], "{key}");
                assert_eq!(model.question(), None, "{key}");
                assert_eq!(
                    model.notice(),
                    Some(format!("{key} works on a service row").as_str())
                );
                assert_ne!(model.tab(), Tab::Terminal);
            }
        }
    }

    #[test]
    fn in_the_first_chooser_no_move_and_no_answer_sends_a_command_on_any_row() {
        let mut environment = environment_located("infrahub").environment();
        environment.services.host = Host::External;
        let rows = vec![
            stack("one", &[("SONDA_SERVER_URL", "http://one:1")]),
            Stack {
                environment: Some(environment),
                ..stack("ext", &[])
            },
            refused_stack("old-lab"),
            Stack {
                kind: StackKind::BookLab,
                ..stack("ch1", &[])
            },
            sonda_stack(),
        ];
        let answering: Vec<usize> = (0..rows.len())
            .filter(|index| watched(&rows[*index]))
            .collect();
        let mut model = Model::new(Start {
            urls: Urls {
                set: SERVICES.iter().map(|row| row.service).collect(),
                ..Urls::defaults()
            },
            ..start(rows)
        });

        assert_eq!(model.ask_changes(), []);
        for typed in "kjjjjkkkk".chars() {
            assert_eq!(ch(&mut model, typed), [], "{typed}");
            assert_eq!(model.ask_changes(), [], "{typed}");
            let row = model.selected_stack();
            for &index in &answering {
                assert_eq!(model.apply(every_service_up(index)), [], "{row} {index}");
                let health = Update::Health(index, vec![health("loki", "ok")]);
                assert_eq!(model.apply(health), [], "{row} {index}");
            }
        }
    }

    #[test]
    fn an_environment_located_lab_still_lists_the_environments() {
        let one = fixture("env-one");
        let located = locate(&one, Some(&one)).unwrap();

        let stacks = stacks(Some(&located), vec![readable("a", "A", one.clone())]).unwrap();

        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].kind, StackKind::Environment);
    }

    #[test]
    fn a_labcli_lab_gives_one_stack_named_after_its_folder() {
        let dir = fixture("labcli-example");
        let located = locate(&dir, Some(&dir)).unwrap();

        let stacks = stacks(Some(&located), vec![readable("a", "A", dir.clone())]).unwrap();

        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].name, "labcli-example");
        assert_eq!(stacks[0].kind, StackKind::Lab);
        assert_eq!(stacks[0].path, dir);
        assert_eq!(stacks[0].compose, located.compose(None));
        assert_eq!(stacks[0].project, None);
    }

    #[test]
    fn an_environment_gives_one_stack_with_its_project() {
        let dir = fixture("labcli-yaml");
        let located = locate(&dir, Some(&dir)).unwrap();

        let stacks = stacks(
            Some(&located),
            vec![readable("labcli-yaml", "labcli-yaml", dir.clone())],
        )
        .unwrap();

        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].name, "labcli-yaml");
        assert_eq!(stacks[0].kind, StackKind::Environment);
        assert_eq!(stacks[0].path, dir);
        assert_eq!(stacks[0].compose, located.compose(None));
        assert_eq!(stacks[0].project.as_deref(), Some("nobs-t-yaml"));
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str, env: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("nobs-shell-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(".env"), env).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_unreadable_env_is_an_error_for_the_located_lab_and_empty_for_an_environment() {
        let bad = Scratch::new("bad-env", "=x\n");
        let located = Located {
            dir: bad.0.clone(),
            kind: Kind::LabcliLab,
        };
        let error = stacks(Some(&located), vec![]).unwrap_err();
        assert!(error.contains("empty key"), "{error}");

        let environments = vec![readable("w", "W", bad.0.clone())];
        let stacks = stacks(None, environments).unwrap();
        assert_eq!(stacks[0].env, EnvPairs::default());

        let error = sonda_only(&bad.0).unwrap_err();
        assert!(error.ends_with("line 1: empty key"), "{error}");
    }

    #[test]
    fn an_unreadable_env_of_the_located_environment_is_an_error() {
        let copy = Scratch::new("bad-environment-env", "=x\n");
        let one = fixture("env-one");
        for file in ["nobs.toml", "docker-compose.yml"] {
            fs::copy(one.join(file), copy.0.join(file)).unwrap();
        }
        let located = locate(&copy.0, Some(&copy.0)).unwrap();
        assert!(matches!(located.kind, Kind::Environment(_)));

        let error =
            stacks(Some(&located), vec![readable("one", "One", copy.0.clone())]).unwrap_err();

        assert!(error.ends_with("line 1: empty key"), "{error}");
    }

    #[test]
    fn a_book_lab_without_chapters_is_an_error() {
        let located = Located {
            dir: PathBuf::from("/nonexistent-book-lab"),
            kind: Kind::BookLab(None),
        };
        let error = stacks(Some(&located), vec![]).unwrap_err();
        assert!(error.contains("/nonexistent-book-lab/chapters"), "{error}");
    }

    #[test]
    fn a_debug_line_of_the_env_pairs_or_a_stack_shows_the_key_and_hides_the_value() {
        let folder = Scratch::new("debug-env", "NOBS_T_KEY=nobs-t-not-a-secret\n");
        let stack = sonda_only(&folder.0).unwrap();
        let begin = start(vec![stack.clone()]);
        for printed in [
            format!("{:?}", stack.env),
            format!("{stack:?}"),
            format!("{begin:?}"),
        ] {
            assert!(printed.contains("NOBS_T_KEY"), "{printed}");
            assert!(!printed.contains("nobs-t-not-a-secret"), "{printed}");
        }
    }

    #[test]
    fn a_debug_line_of_the_sonda_target_shows_a_key_is_set_and_hides_the_key() {
        let sonda = SondaTarget {
            server: None,
            api_key: Some("nobs-t-not-a-secret".to_string()),
        };
        let begin = Start {
            sonda: sonda.clone(),
            ..start(Vec::new())
        };
        for printed in [format!("{sonda:?}"), format!("{begin:?}")] {
            assert!(printed.contains("api_key: Some(\"..\")"), "{printed}");
            assert!(!printed.contains("nobs-t-not-a-secret"), "{printed}");
        }
        let unset = SondaTarget {
            api_key: None,
            ..sonda
        };
        assert!(format!("{unset:?}").contains("api_key: None"));
    }

    #[test]
    fn the_sonda_only_stack_reads_the_env_of_its_folder() {
        let folder = Scratch::new("sonda-env", "SONDA_SERVER_URL=http://s:9\n");

        let stack = sonda_only(&folder.0).unwrap();

        assert_eq!(stack.name, "sonda only");
        assert_eq!(stack.kind, StackKind::Sonda);
        assert_eq!(stack.path, folder.0);
        assert_eq!(stack.compose, folder.0);
        assert_eq!(stack.project, None);
        assert_eq!(
            stack.env,
            [("SONDA_SERVER_URL".to_string(), "http://s:9".to_string())]
                .into_iter()
                .collect()
        );
    }

    const LINES: &str = concat!(
        r#"{"Service":"grafana","State":"running","Health":"healthy","Publishers":[{"PublishedPort":3000}],"RunningFor":"2 hours ago"}"#,
        "\n",
        r#"{"Service":"loki","State":"running","Health":"unhealthy","Publishers":[{"PublishedPort":3100}],"RunningFor":"2 hours ago"}"#,
        "\n",
        r#"{"Service":"sleeper","State":"exited","Publishers":[],"RunningFor":"5 minutes ago"}"#,
        "\n"
    );

    const LIST: &str = r#"[
        {"Service":"grafana","State":"running","Health":"healthy","Publishers":[{"PublishedPort":3000}],"RunningFor":"2 hours ago"},
        {"Service":"loki","State":"running","Health":"unhealthy","Publishers":[{"PublishedPort":3100}],"RunningFor":"2 hours ago"},
        {"Service":"sleeper","State":"exited","Publishers":[],"RunningFor":"5 minutes ago"}
    ]"#;

    fn health(service: &str, state: &str) -> Health {
        Health {
            service: service.to_string(),
            state: state.to_string(),
        }
    }

    #[test]
    fn the_services_table_has_the_five_columns_from_both_ps_shapes_and_probe_health() {
        for text in [LINES, LIST] {
            let mut model = opened(&["autocon5"]);
            let at = Instant::now();
            model.tick(at, UNIX_EPOCH, (80, 24));
            model.apply(Update::Health(
                0,
                vec![health("grafana", "ok"), health("loki", "http 503")],
            ));

            model.apply(listing(0, lab::services(text)));

            let services = model.services();
            assert_eq!(services.len(), 3);
            assert_eq!(
                services[0],
                Service {
                    name: "grafana".to_string(),
                    state: "running".to_string(),
                    health: Some("ok".to_string()),
                    port: Some("3000".to_string()),
                    age: Some("2 hours".to_string()),
                    container_health: Some("healthy".to_string()),
                    exit_code: None,
                    image: None,
                    status: None,
                    publishers: vec![lab::Publisher {
                        url: None,
                        published_port: Some(3000),
                        target_port: None,
                        protocol: None,
                    }],
                }
            );
            assert_eq!(services[1].health.as_deref(), Some("http 503"));
            assert_eq!(services[1].container_health.as_deref(), Some("unhealthy"));
            assert_eq!(services[2].container_health, None);
            assert_eq!(services[1].port.as_deref(), Some("3100"));
            assert_eq!(services[2].name, "sleeper");
            assert_eq!(services[2].state, "exited");
            assert_eq!(services[2].health, None);
            assert_eq!(services[2].port, None);
            assert_eq!(services[2].age.as_deref(), Some("5 minutes"));
        }
    }

    #[test]
    fn health_that_arrives_after_the_services_is_merged_by_name() {
        let mut model = opened(&["autocon5"]);
        model.apply(listing(0, lab::services(LINES)));
        assert_eq!(model.services()[0].health, None);

        model.apply(Update::Health(0, vec![health("grafana", "down")]));
        model.apply(Update::Health(1, vec![health("loki", "ok")]));

        assert_eq!(model.services()[0].health.as_deref(), Some("down"));
        assert_eq!(model.services()[1].health, None);
    }

    fn url_of(model: &Model) -> String {
        model.sonda().server().to_string()
    }

    #[test]
    fn each_open_environment_takes_its_own_sonda_address() {
        let mut stacks = vec![
            stack("x", &[("SONDA_SERVER_URL", "http://x:1")]),
            stack("y", &[]),
            stack("z", &[("SONDA_SERVER_URL", "   ")]),
        ];
        for url in [
            "http://x:1",
            "http://localhost:8085",
            "http://localhost:8085",
        ] {
            assert_eq!(url_of(&opened_among(stacks.clone())), url);
            stacks.rotate_left(1);
        }
    }

    #[test]
    fn the_sonda_only_stack_uses_the_default_sonda_address() {
        let model = Model::new(Start {
            chooser: false,
            ..start(vec![sonda_stack()])
        });

        assert_eq!(url_of(&model), "http://localhost:8080");
        assert_eq!(model.tab(), Tab::Sonda);
        assert_eq!(model.focus(), Focus::Tabs);
    }

    #[test]
    fn the_server_flag_wins_over_the_env_and_the_defaults() {
        let stacks = vec![
            stack("x", &[("SONDA_SERVER_URL", "http://x:1")]),
            stack("y", &[]),
            sonda_stack(),
        ];
        let mut model = Model::new(Start {
            sonda: target(Some("http://flag:9")),
            ..environment_start(stacks)
        });
        ch(&mut model, '2');
        assert_eq!(url_of(&model), "http://flag:9");
        ch(&mut model, 'j');
        assert_eq!(url_of(&model), "http://flag:9");
        ch(&mut model, 'j');
        assert_eq!(url_of(&model), "http://flag:9");
    }

    #[test]
    fn moving_to_another_chapter_clears_the_services_health_and_logs_and_leaves_the_logs_tab() {
        let mut model = book_model();
        ch(&mut model, '2');
        with_services(&mut model, &["grafana"]);
        model.apply(Update::Health(0, vec![health("grafana", "ok")]));
        ch(&mut model, 'l');
        ch(&mut model, 'l');
        assert_eq!(model.tab(), Tab::Logs);
        ch(&mut model, 'o');
        ch(&mut model, 'o');

        ch(&mut model, 'e');
        ch(&mut model, 'j');
        assert_eq!(code(&mut model, KeyCode::Enter), [Command::SelectStack(1)]);

        assert_eq!(model.services(), []);
        assert_eq!(model.logs(), None);
        assert_eq!(model.tab(), Tab::Overview);
        model.apply(listing(1, Ok(vec![row("grafana", "running")])));
        assert_eq!(model.services()[0].health, None);
    }

    fn timed(lines: &[&str]) -> Vec<String> {
        lines
            .iter()
            .map(|line| format!("2025-01-01T00:00:00Z {line}"))
            .collect()
    }

    fn logs_open(service: &str) -> Model {
        let mut model = opened(&["a"]);
        with_services(&mut model, &[service]);
        ch(&mut model, 'l');
        ch(&mut model, 'l');
        model
    }

    fn shown(model: &Model) -> Vec<String> {
        let (_, lines, _, _) = model.logs().unwrap();
        lines
            .into_iter()
            .map(|line| stamped(line).1.to_string())
            .collect()
    }

    #[test]
    fn a_listed_service_opens_its_logs_and_timed_lines_are_appended_without_their_time() {
        let mut model = opened(&["a"]);
        let asked = model.apply(listing(0, Ok(vec![row("grafana", "running")])));
        assert!(asked.ends_with(&[
            Command::Depends(0),
            Command::OpenLogs {
                stack: 0,
                service: "grafana".to_string()
            }
        ]));
        ch(&mut model, 'l');
        assert_eq!(ch(&mut model, 'l'), []);
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(shown(&model), Vec::<String>::new());

        model.apply(Update::Logs(0, "grafana".to_string(), Ok(timed(&["one"]))));
        model.apply(Update::Logs(
            0,
            "grafana".to_string(),
            Ok(timed(&["two words"])),
        ));
        model.apply(Update::Logs(0, "loki".to_string(), Ok(timed(&["other"]))));

        assert_eq!(shown(&model), ["one", "two words"]);
    }

    #[test]
    fn colour_codes_leave_no_remains_and_a_line_that_lost_its_escape_stays_as_it_came() {
        assert_eq!(plain("\x1b[32mINFO\x1b[0m: up"), "INFO: up");
        assert_eq!(
            plain("\x1b]8;;http://x\x1b\\link\x1b]8;;\x07 end"),
            "link end"
        );
        assert_eq!(plain("a\x1bb"), "ab");
        assert_eq!(plain("[32mINFO[0m: up"), "[32mINFO[0m: up");

        let mut model = logs_open("grafana");
        model.apply(Update::Logs(
            0,
            "grafana".to_string(),
            Ok(timed(&["\x1b[32mINFO\x1b[0m: started"])),
        ));
        assert_eq!(shown(&model), ["INFO: started"]);
    }

    #[test]
    fn the_logs_keep_the_last_2000_lines() {
        let mut model = logs_open("grafana");
        let lines: Vec<String> = (0..2100)
            .map(|n| format!("2025-01-01T00:00:00Z n{n}"))
            .collect();

        model.apply(Update::Logs(0, "grafana".to_string(), Ok(lines)));

        let kept = shown(&model);
        assert_eq!(kept.len(), 2000);
        assert_eq!(kept[0], "n100");
        assert_eq!(kept[1999], "n2099");
    }

    #[test]
    fn f_toggles_following_and_a_paused_log_scrolls() {
        let mut model = logs_open("grafana");
        let lines: Vec<String> = (0..5).map(|n| format!("t n{n}")).collect();
        model.apply(Update::Logs(0, "grafana".to_string(), Ok(lines)));
        assert_eq!(ch(&mut model, 'j'), []);
        assert_eq!(model.logs().unwrap().3, 0);

        assert_eq!(ch(&mut model, 'f'), [Command::Follow(false)]);
        assert!(!model.logs().unwrap().2);
        ch(&mut model, 'k');
        code(&mut model, KeyCode::Up);
        assert_eq!(model.logs().unwrap().3, 2);
        ch(&mut model, 'j');
        assert_eq!(model.logs().unwrap().3, 1);
        for _ in 0..9 {
            ch(&mut model, 'k');
        }
        assert_eq!(model.logs().unwrap().3, 4);

        assert_eq!(ch(&mut model, 'f'), [Command::Follow(true)]);
        assert!(model.logs().unwrap().2);
        assert_eq!(model.logs().unwrap().3, 0);
    }

    #[test]
    fn a_logs_filter_hides_the_lines_without_the_text() {
        let mut model = logs_open("grafana");
        model.apply(Update::Logs(
            0,
            "grafana".to_string(),
            Ok(timed(&["start ok", "error disk", "stop ok"])),
        ));

        ch(&mut model, '/');
        assert!(model.typing());
        typed(&mut model, "ok");
        code(&mut model, KeyCode::Enter);

        assert_eq!(shown(&model), ["start ok", "stop ok"]);
        ch(&mut model, '/');
        code(&mut model, KeyCode::Esc);
        assert_eq!(shown(&model), ["start ok", "error disk", "stop ok"]);
        assert_eq!(model.tab(), Tab::Logs);
    }

    #[test]
    fn esc_in_the_logs_returns_to_the_list_and_keeps_the_logs_of_the_selected_service() {
        let mut model = logs_open("grafana");

        assert_eq!(code(&mut model, KeyCode::Esc), []);

        assert_eq!(model.logs().unwrap().0, "grafana");
        assert_eq!(model.tab(), Tab::Overview);
        assert_eq!(model.focus(), Focus::List);
        assert!(!model.quit());
    }

    #[test]
    fn a_failed_logs_poll_sets_the_error_for_that_service() {
        let mut model = logs_open("grafana");

        model.apply(Update::Logs(
            0,
            "grafana".to_string(),
            Err("gone".to_string()),
        ));

        let (source, text, _) = model.error().unwrap();
        assert_eq!((source, text), ("docker logs", "grafana: gone"));
    }

    #[test]
    fn a_logs_answer_after_a_failure_removes_that_service_s_error() {
        let mut model = logs_open("grafana");
        model.apply(Update::Logs(
            0,
            "grafana".to_string(),
            Err("gone".to_string()),
        ));

        model.apply(Update::Logs(0, "grafana".to_string(), Ok(timed(&["back"]))));

        assert_eq!(model.error(), None);
    }

    #[test]
    fn a_logs_answer_for_a_stack_not_selected_adds_no_line_and_removes_its_error() {
        let mut model = opened(&["a", "b"]);
        with_services(&mut model, &["grafana"]);
        ch(&mut model, 'l');
        ch(&mut model, 'l');
        model.apply(Update::Logs(
            0,
            "grafana".to_string(),
            Err("gone".to_string()),
        ));
        assert_eq!(model.selected_stack(), 0);
        assert_eq!(model.error().unwrap().0, "docker logs");

        model.apply(Update::Logs(
            1,
            "grafana".to_string(),
            Ok(timed(&["other"])),
        ));

        assert_eq!(shown(&model), Vec::<String>::new());
        assert_eq!(model.error(), None);
    }

    #[test]
    fn too_small_is_true_below_60_columns_or_15_rows_and_blocks_every_key_but_quit() {
        for (columns, rows) in [(59, 15), (60, 14)] {
            let mut model = opened(&["a", "b"]);
            with_services(&mut model, &["grafana", "loki"]);
            small(&mut model, columns, rows);
            assert!(model.too_small(), "{columns}x{rows}");
            ch(&mut model, 'j');
            assert_eq!(model.selected_service(), 0);
            assert_eq!(ch(&mut model, 'q'), [Command::Quit]);
            assert!(model.quit());
        }
        let mut model = opened(&["a", "b"]);
        with_services(&mut model, &["grafana", "loki"]);
        small(&mut model, 60, 15);
        assert!(!model.too_small());
        ch(&mut model, 'j');
        assert_eq!(model.selected_service(), 1);
    }

    #[test]
    fn stopped_gives_an_error_x_clears_it_and_a_later_ps_answer_keeps_other_sources() {
        let mut model = opened(&["a"]);
        let at = Instant::now();
        model.tick(at, UNIX_EPOCH, (80, 24));

        model.apply(Update::Stopped("sonda".to_string()));

        assert_eq!(model.error(), Some(("sonda", "polling stopped", at)));
        with_services(&mut model, &["grafana"]);
        assert_eq!(model.error(), Some(("sonda", "polling stopped", at)));
        ch(&mut model, 'x');
        assert_eq!(model.error(), None);

        model.apply(listing(0, Err("exit 1".to_string())));
        assert_eq!(model.error(), Some(("ps a", "exit 1", at)));
        with_services(&mut model, &["grafana"]);
        assert_eq!(model.error(), None);
    }

    #[test]
    fn a_source_that_could_not_be_opened_is_named_on_the_error_row() {
        let reason = "INFRAHUB_API_TOKEN is required (set it in .env or pass --token).";
        let lab = environment_located("infrahub");
        let own = own_row(&lab);
        let mut model = Model::new(Start {
            lab: Some(lab),
            source: None,
            source_error: Some(reason.to_string()),
            home: Workbench::Devices,
            chooser: false,
            ..start(vec![own])
        });

        model.tick(Instant::now(), UNIX_EPOCH, (80, 24));

        let (source, text, _) = model.error().unwrap();
        assert_eq!((source, text), ("sot", reason));
        ch(&mut model, 'x');
        assert_eq!(model.error(), None);
    }

    #[test]
    fn the_clock_the_time_and_the_size_come_from_tick() {
        let mut model = opened(&["a"]);
        let at = Instant::now();

        model.tick(
            at,
            UNIX_EPOCH + Duration::from_secs(1_794_231_727),
            (100, 30),
        );

        assert_eq!(model.clock(), "13:42:07");
        assert_eq!(model.now(), at);
        assert!(!model.too_small());
    }

    #[test]
    fn a_sonda_note_and_a_sonda_update_reach_the_slice_22_model() {
        let mut model = sonda_tab();
        sonda_rows(&mut model);
        model.apply(Update::Note(data::Note {
            at: Instant::now(),
            text: "loaded x1".to_string(),
        }));

        assert_eq!(model.sonda().rows().len(), 2);
        assert_eq!(model.sonda().status(Instant::now()), Some("loaded x1"));
    }

    #[test]
    fn the_header_names_the_lab_its_kind_and_the_source_of_truth() {
        let mut ws = stack("autocon5", &[("INFRAHUB_ADDRESS", "http://i:8000")]);
        ws.path = fixture("env-one");
        let dir = fixture("env-one");
        let located = locate(&dir, Some(&dir)).unwrap();
        let model = Model::new(Start {
            nodes: located.nodes(),
            topology: Some(located.topology()),
            backend: Some(located.environment().sot.backend),
            lab: Some(located),
            chooser: false,
            ..start(vec![ws])
        });
        assert_eq!(
            place_and_sot(&model),
            "environment nobs-t-one  sot infrahub"
        );

        let other = Stack {
            environment: Some(Environment {
                name: "other".to_string(),
                ..locate(&dir, Some(&dir)).unwrap().environment()
            }),
            ..stack("other", &[])
        };
        let model = opened_among(vec![other, stack("one", &[])]);
        assert_eq!(place_and_sot(&model), "environment other  sot infrahub");

        let mut plain = stack("autocon5", &[("INFRAHUB_ADDRESS", "  ")]);
        plain.path = fixture("book-lab");
        let book = fixture("book-lab");
        let model = Model::new(Start {
            nodes: locate(&book, Some(&book)).unwrap().nodes(),
            topology: Some(locate(&book, Some(&book)).unwrap().topology()),
            lab: Some(locate(&book, Some(&book)).unwrap()),
            backend: Some(
                locate(&book, Some(&book))
                    .unwrap()
                    .environment()
                    .sot
                    .backend,
            ),
            source: Some(lab_vars_source("book-lab/containerlab/lab_vars.yml")),
            chooser: false,
            ..start(vec![plain])
        });
        assert_eq!(place_and_sot(&model), "book lab book-lab  sot file");

        let chosen = stacks(None, vec![readable("lab", "Lab", fixture("device-lab"))]);
        let model = Model::new(Start {
            chooser: false,
            ..start(chosen.unwrap())
        });
        assert_eq!(place_and_sot(&model), "environment lab  sot file");

        assert_eq!(
            chooser(&["a"]).place(),
            ("no environment open", String::new())
        );

        let model = Model::new(Start {
            chooser: false,
            ..start(vec![sonda_stack()])
        });
        assert_eq!(
            model.place(),
            ("sonda only", "http://localhost:8080".to_string())
        );
    }

    fn place_on_each_workbench(model: &mut Model) -> Vec<(Workbench, String)> {
        ['1', '2', '3', '4']
            .map(|key| {
                ch(model, key);
                (model.workbench(), place_text(model))
            })
            .to_vec()
    }

    fn place_text(model: &Model) -> String {
        let (label, name) = model.place();
        format!("{label} {name}")
    }

    #[test]
    fn after_a_pick_every_workbench_names_the_picked_environment() {
        for (picked, before) in [("other", "one"), ("one", "other")] {
            let mut model = opened(&[picked, before]);
            model.nodes_from = Some(Nodes::Topology);
            let place = format!("environment {picked}");

            assert_eq!(
                place_on_each_workbench(&mut model),
                [
                    (Workbench::Devices, place.clone()),
                    (Workbench::Services, place.clone()),
                    (Workbench::Lab, place.clone()),
                    (Workbench::Observability, place),
                ]
            );
        }
    }

    #[test]
    fn the_reopened_chooser_keeps_the_header_it_was_opened_from() {
        let sonda_start = || {
            Model::new(Start {
                chooser: false,
                ..start(vec![stack("a", &[]), sonda_stack()])
            })
        };
        for (mut model, place) in [
            (started_in_one(), "environment nobs-t-one"),
            (opened(&["other", "one"]), "environment other"),
            (opened(&["a", "b"]), "environment a"),
            (sonda_start(), "sonda only http://localhost:8080"),
        ] {
            assert_eq!(place_text(&model), place);

            for key in ['e', 'j', 'k', 'k'] {
                ch(&mut model, key);

                assert!(model.chooser_reopened());
                assert_eq!(place_text(&model), place, "{key}");
            }
        }
    }

    #[test]
    fn every_chapter_of_a_book_lab_keeps_the_lab_in_the_header() {
        let mut model = book_model();
        assert_eq!(model.chapters(), [0, 1]);

        for (row, chapter) in [('j', 1), ('k', 0)] {
            pick_stack(&mut model, row);

            assert_eq!(model.selected_stack(), chapter);
            for (workbench, place) in place_on_each_workbench(&mut model) {
                assert_eq!(place, "book lab book-lab", "{chapter} {workbench:?}");
            }
        }
    }

    fn book_lab_with(stacks: Vec<Stack>) -> Model {
        let dir = fixture("book-lab");
        let located = locate(&dir, Some(&dir)).unwrap();
        Model::new(Start {
            nodes: located.nodes(),
            topology: Some(located.topology()),
            lab: Some(located),
            chooser: false,
            ..start(stacks)
        })
    }

    #[test]
    fn a_book_lab_without_chapters_keeps_its_own_name_beside_another_environment() {
        let mut model = book_lab_with(vec![stack("other", &[])]);

        for (workbench, place) in place_on_each_workbench(&mut model) {
            assert_eq!(place, "book lab book-lab", "{workbench:?}");
        }
    }

    #[test]
    fn a_book_lab_without_chapters_does_not_open_a_refused_environment() {
        let mut model = book_lab_with(vec![refused_stack("old-lab")]);
        for (workbench, place) in place_on_each_workbench(&mut model) {
            assert_eq!(place, "book lab book-lab", "{workbench:?}");
        }
        ch(&mut model, '2');
        assert_eq!(model.stack_drawn(), None);
        for action in ACTIONS.iter().filter(|action| action.row == Row::Stack) {
            assert!(!offered(action, &model), "{}", action.key);
            assert_eq!(ch(&mut model, action.key), [], "{}", action.key);
            assert_eq!(model.question(), None, "{}", action.key);
            assert!(model.run().is_none(), "{}", action.key);
        }
    }

    #[test]
    fn a_book_lab_without_chapters_has_no_open_row_and_no_key_acts_on_another_environment() {
        let others = || {
            vec![
                stack("other", &[("SONDA_SERVER_URL", "http://other:1")]),
                stack("two", &[]),
            ]
        };
        let mut model = book_lab_with(others());
        let mut sent = model.ask_changes();
        sent.extend(ch(&mut model, '2'));
        for update in [
            every_service_up(0),
            Update::Health(0, vec![health("loki", "ok")]),
            Update::Logs(0, "loki".to_string(), Ok(timed(&["first"]))),
            Update::Depends(0, Ok(BTreeMap::from([("loki".to_string(), Vec::new())]))),
        ] {
            sent.extend(model.apply(update));
        }

        assert_eq!(sent, []);
        assert_eq!(model.stack_drawn(), None);
        assert_eq!(model.services(), []);
        assert_eq!(model.health, []);
        assert_eq!(model.depends, None);
        assert!(!model.logs_open());
        assert_eq!(model.sonda().server(), Sonda::DEFAULT_URL);
        for row in &SERVICES {
            assert_eq!(model.reach(row.service), Reach::NotInLab, "{}", row.word);
        }
        let mut beside_refused = book_lab_with(vec![refused_stack("old-lab")]);
        ch(&mut beside_refused, '2');
        assert_eq!(frame(&model), frame(&beside_refused));
        assert!(frame(&model).contains("no services in this environment"));

        for key in ['u', 'd', 'b', 't', 'X'].map(KeyCode::Char) {
            assert_eq!(code(&mut model, key), [], "{key:?}");
            assert_eq!(model.question(), None, "{key:?}");
            assert!(model.run().is_none(), "{key:?}");
        }
        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(model.focus(), Focus::List);
        assert_eq!(ch(&mut model, 'r'), [Command::Refresh]);

        assert_eq!(ch(&mut model, 'e'), []);
        assert_eq!(model.selected_stack(), 0);
        assert!(frame(&model).contains("▌ other"));
        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(model.take_pick(), Some(0));
    }

    #[test]
    fn a_book_lab_without_chapters_shows_no_chapter_of_another_book_lab_and_sends_nothing_for_it() {
        let chapter = Stack {
            kind: StackKind::BookLab,
            ..stack("other-ch1", &[("SONDA_SERVER_URL", "http://other:1")])
        };
        let mut model = book_lab_with(vec![chapter]);
        let mut sent = model.ask_changes();
        sent.extend(ch(&mut model, '2'));
        sent.extend(model.apply(every_service_up(0)));

        assert_eq!(sent, []);
        assert_eq!(model.stack_drawn(), None);
        assert_eq!(model.services(), []);
        assert!(model.chapters().is_empty());
        assert_eq!(model.selected_chapter(), None);
        assert_eq!(model.sonda().server(), Sonda::DEFAULT_URL);
        for (workbench, row) in [('2', Row::Stack), ('3', Row::Chapter)] {
            ch(&mut model, workbench);
            assert!(!frame(&model).contains("other-ch1"), "{workbench}");
            for action in ACTIONS.iter().filter(|action| action.row == row) {
                assert!(!offered(action, &model), "{}", action.key);
                assert_eq!(ch(&mut model, action.key), [], "{}", action.key);
                assert_eq!(model.question(), None, "{}", action.key);
                assert!(model.run().is_none(), "{}", action.key);
            }
        }
    }

    #[test]
    fn a_lab_without_any_stack_keeps_its_own_name_in_the_header() {
        let mut model = book_lab_with(Vec::new());

        for (workbench, place) in place_on_each_workbench(&mut model) {
            assert_eq!(place, "book lab book-lab", "{workbench:?} without a stack");
        }
    }

    fn place_and_sot(model: &Model) -> String {
        format!("{}  sot {}", place_text(model), model.sot())
    }

    #[test]
    fn the_located_labs_own_stack_is_selected_at_the_start() {
        let one = fixture("env-one");
        let mut second = stack("two", &[]);
        second.path = one.clone();
        let model = Model::new(Start {
            nodes: locate(&one, Some(&one)).unwrap().nodes(),
            topology: Some(locate(&one, Some(&one)).unwrap().topology()),
            lab: Some(locate(&one, Some(&one)).unwrap()),
            chooser: false,
            ..start(vec![stack("one", &[]), second])
        });

        assert_eq!(model.selected_stack(), 1);
        assert_eq!(model.tab(), Tab::Overview);
        assert_eq!(model.focus(), Focus::List);
    }

    fn lab_vars_source(relative: &str) -> Arc<dyn SourceOfTruth> {
        let text = fs::read_to_string(fixture(relative)).unwrap();
        Arc::new(Fixed::from_lab_vars(&lab_vars::read(&text).unwrap()))
    }

    pub(crate) fn environment_source() -> Arc<dyn SourceOfTruth> {
        lab_vars_source("env-one/lab_vars.yml")
    }

    #[test]
    fn a_page_is_one_row_in_a_box_of_one_row_and_before_the_first_frame() {
        let mut model = Model::new(start(vec![stack("a", &[])]));
        assert_eq!(model.page(), 1);
        model.set_shown(1);
        assert_eq!(model.page(), 1);
        model.set_shown(10);
        assert_eq!(model.page(), 9);
    }

    pub(crate) fn environment_located(backend: &str) -> Located {
        let dir = fixture("env-one");
        let mut located = locate(&dir, Some(&dir)).unwrap();
        if let (Kind::Environment(environment), "file") = (&mut located.kind, backend) {
            environment.sot.backend = Backend::File {
                path: PathBuf::from("lab_vars.yml"),
            };
        }
        located
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    pub(crate) fn alert(device: &str, name: &str, starts_at: &str) -> Alert {
        Alert {
            labels: map(&[("alertname", name), ("device", device)]),
            state: "active".to_string(),
            silenced: false,
            inhibited: false,
            starts_at: starts_at.to_string(),
            silenced_by: Vec::new(),
            annotations: BTreeMap::new(),
        }
    }

    pub(crate) fn peer_samples(value: f64) -> Vec<Sample> {
        ["10.1.2.2", "10.1.7.2", "10.1.99.2"]
            .into_iter()
            .map(|peer| Sample {
                labels: map(&[
                    ("__name__", "bgp_oper_state"),
                    ("device", "srl1"),
                    ("peer_address", peer),
                    ("afi_safi_name", "ipv4-unicast"),
                    ("name", "default"),
                ]),
                value,
            })
            .collect()
    }

    fn log_line(nanoseconds: i64, text: &str) -> Line {
        Line {
            nanoseconds,
            text: text.to_string(),
        }
    }

    fn srl1() -> Command {
        Command::SelectDevice("srl1".to_string())
    }

    fn own_row(lab: &Located) -> Stack {
        Stack {
            path: lab.dir.clone(),
            ..stack("a", &[])
        }
    }

    pub(crate) fn devices_model(lab: Located) -> Model {
        let own = own_row(&lab);
        devices_model_of(lab, vec![own])
    }

    fn started_in_one() -> Model {
        let lab = environment_located("infrahub");
        let own = Stack {
            path: lab.dir.clone(),
            ..stack("one", &[])
        };
        devices_model_of(lab, vec![own, stack("other", &[]), sonda_stack()])
    }

    pub(crate) fn devices_model_of(lab: Located, stacks: Vec<Stack>) -> Model {
        let source = environment_source();
        let mut model = Model::new(Start {
            nodes: lab.nodes(),
            topology: Some(lab.topology()),
            lab: Some(lab),
            source: Some(source.clone()),
            home: Workbench::Devices,
            chooser: false,
            ..start(stacks)
        });
        model.apply(every_service_up(0));
        model.apply(Update::Devices(Ok(source.devices().unwrap())));
        model.apply(Update::Alerts(Ok(vec![alert(
            "srl2",
            "BgpSessionNotUp",
            "2026-11-09T13:53:32Z",
        )])));
        model
    }

    pub(crate) fn lab_devices_model() -> Model {
        lab_model("book-lab", "book-lab/containerlab/lab_vars.yml")
    }

    pub(crate) fn lab_devices_that_ask() -> Model {
        let mut model = lab_devices_model();
        let actions = &mut model.environment.as_mut().unwrap().actions;
        actions.write = nobs_core::environment::Allow::Ask;
        actions.written = true;
        model
    }

    pub(crate) fn sonda_that_asks() -> Model {
        let mut model = sonda_tab();
        sonda_rows(&mut model);
        model.stacks[0].environment = Some(written(nobs_core::environment::Allow::Ask));
        model
    }

    fn lab_model(folder: &str, lab_vars: &str) -> Model {
        lab_model_finding(folder, lab_vars, finding(Some(USER), Some(SECRET)))
    }

    fn lab_model_finding(folder: &str, lab_vars: &str, login: Lookup) -> Model {
        let dir = fixture(folder);
        let source = lab_vars_source(lab_vars);
        let own = Stack {
            path: dir.clone(),
            ..stack("a", &[])
        };
        let mut model = Model::new(Start {
            nodes: locate(&dir, Some(&dir)).unwrap().nodes(),
            topology: Some(locate(&dir, Some(&dir)).unwrap().topology()),
            lab: Some(locate(&dir, Some(&dir)).unwrap()),
            source: Some(source.clone()),
            home: Workbench::Devices,
            chooser: false,
            login,
            ..start(vec![own])
        });
        model.apply(Update::Devices(Ok(source.devices().unwrap())));
        model
    }

    #[test]
    fn minus_and_plus_change_the_window_on_the_device_overview() {
        let mut model = devices_model(environment_located("infrahub"));
        code(&mut model, KeyCode::Enter);
        assert_eq!(model.tab(), Tab::Overview);

        assert_eq!(ch(&mut model, '-'), [Command::Window(15)]);
        assert_eq!(model.window(), 15);
        assert_eq!(ch(&mut model, '+'), [Command::Window(30)]);
    }

    #[test]
    fn the_device_keys_open_the_tabs_move_the_window_pause_the_logs_filter_and_pick_an_alert() {
        let mut model = devices_model(environment_located("infrahub"));
        assert_eq!(model.focus(), Focus::List);

        let commands = code(&mut model, KeyCode::Enter);
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Overview));
        assert_eq!(commands, [srl1(), Command::OpenTab(Tab::Overview)]);

        for expected in [Tab::Interfaces, Tab::Timeline, Tab::Logs, Tab::Overview] {
            let commands = ch(&mut model, ']');
            assert_eq!(model.tab(), expected);
            assert_eq!(commands, [srl1(), Command::OpenTab(expected)]);
        }
        assert_eq!(ch(&mut model, '['), [srl1(), Command::OpenTab(Tab::Logs)]);
        assert_eq!(
            ch(&mut model, '['),
            [srl1(), Command::OpenTab(Tab::Timeline)]
        );
        assert_eq!(model.tab(), Tab::Timeline);

        assert_eq!(ch(&mut model, '-'), [Command::Window(15)]);
        assert_eq!(model.window(), 15);
        assert_eq!(devices::window_text(model.window()), "15m");
        assert_eq!(ch(&mut model, '+'), [Command::Window(30)]);
        assert_eq!(devices::window_text(model.window()), "30m");
        assert_eq!(ch(&mut model, '+'), [Command::Window(60)]);
        assert_eq!(model.window(), 60);
        assert_eq!(devices::window_text(model.window()), "1h");

        assert_eq!(code(&mut model, KeyCode::Esc), []);
        assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Timeline));

        assert_eq!(
            ch(&mut model, 'j'),
            [Command::SelectDevice("srl2".to_string())]
        );
        assert_eq!(model.cursor(), Cursor::Device(1));
        assert_eq!(ch(&mut model, 'j'), []);
        assert_eq!(model.cursor(), Cursor::Alert(0));
        assert_eq!(
            code(&mut model, KeyCode::Enter),
            [
                Command::SelectDevice("srl2".to_string()),
                Command::OpenTab(Tab::Timeline)
            ]
        );
        assert_eq!(model.selected_device().unwrap().name, "srl2");
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Timeline));

        model.tick(
            Instant::now(),
            UNIX_EPOCH + Duration::from_secs(1_794_232_500 + 3 * 3600),
            (80, 24),
        );
        assert!(model.timeline().is_empty());
        model.tick(
            Instant::now(),
            UNIX_EPOCH + Duration::from_secs(1_794_232_500),
            (80, 24),
        );
        assert_eq!(model.timeline().len(), 1);
        assert_eq!(ch(&mut model, 'j'), []);
        assert_eq!(model.timeline_row(), 0);
        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert!(model.popup());
        assert_eq!(code(&mut model, KeyCode::Esc), []);
        assert!(!model.popup());
        assert_eq!(model.focus(), Focus::Tabs);

        ch(&mut model, '2');
        assert_eq!(model.workbench(), Workbench::Services);
        assert_eq!(model.tab(), Tab::Overview);
        ch(&mut model, '1');
        assert_eq!(model.workbench(), Workbench::Devices);
        for expected in [Tab::Interfaces, Tab::Timeline, Tab::Logs] {
            let srl2 = Command::SelectDevice("srl2".to_string());
            assert_eq!(ch(&mut model, ']'), [srl2, Command::OpenTab(expected)]);
        }
        model.apply(Update::DeviceLogs(
            "srl2".to_string(),
            Ok(vec![log_line(1, "link down")]),
        ));
        assert_eq!(ch(&mut model, 'f'), [Command::FollowDevice(false)]);
        assert!(!model.device_logs().unwrap().2);

        assert_eq!(code(&mut model, KeyCode::Esc), []);
        assert_eq!(model.focus(), Focus::List);
        ch(&mut model, '/');
        assert!(model.typing());
        typed(&mut model, "srl1");
        assert_eq!(model.typed_filter(), Some("srl1"));
        code(&mut model, KeyCode::Enter);
        assert!(!model.typing());
        assert_eq!(model.visible_devices(), [0]);
    }

    #[test]
    fn the_services_f_does_not_pause_the_device_logs_and_the_device_f_does_not_pause_the_services_tail(
    ) {
        let mut services = logs_open("grafana");
        services.apply(Update::Logs(0, "grafana".to_string(), Ok(timed(&["one"]))));
        assert_eq!(ch(&mut services, 'f'), [Command::Follow(false)]);

        let mut devices = devices_model(environment_located("infrahub"));
        code(&mut devices, KeyCode::Enter);
        for _ in 0..3 {
            ch(&mut devices, ']');
        }
        assert_eq!(devices.tab(), Tab::Logs);
        devices.apply(Update::DeviceLogs(
            "srl1".to_string(),
            Ok(vec![log_line(1, "link down")]),
        ));
        assert_eq!(ch(&mut devices, 'f'), [Command::FollowDevice(false)]);
        assert_eq!(ch(&mut devices, 'f'), [Command::FollowDevice(true)]);
    }

    #[test]
    fn switching_workbench_tells_the_pollers_which_device_tab_is_open() {
        let mut model = devices_model(environment_located("infrahub"));
        code(&mut model, KeyCode::Enter);
        ch(&mut model, ']');
        ch(&mut model, ']');
        assert_eq!(model.tab(), Tab::Timeline);

        assert_eq!(
            ch(&mut model, '2'),
            [
                Command::OpenTab(Tab::Overview),
                Command::Depends(0),
                Command::OpenLogs {
                    stack: 0,
                    service: "grafana".to_string()
                }
            ]
        );
        assert_eq!(model.tab(), Tab::Overview);
        assert_eq!(
            ch(&mut model, '1'),
            [srl1(), Command::OpenTab(Tab::Overview)]
        );

        for _ in 0..3 {
            ch(&mut model, ']');
        }
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(ch(&mut model, '2'), [Command::OpenTab(Tab::Overview)]);
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(ch(&mut model, '1'), [srl1(), Command::OpenTab(Tab::Logs)]);

        let mut book = book_model();
        book.apply(Update::Devices(Ok(environment_source().devices().unwrap())));
        ch(&mut book, '1');
        assert_eq!(ch(&mut book, '3'), [Command::OpenTab(Tab::Overview)]);
        assert_eq!(ch(&mut book, '2'), []);
    }

    #[test]
    fn a_dead_prometheus_thread_leaves_no_green_ok_behind() {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Metrics(Ok(peer_samples(1.0))));
        assert_eq!(model.device_rows()[0].health, devices::Health::Ok);

        model.apply(Update::Stopped("metrics".to_string()));

        assert_eq!(model.device_rows()[0].health, devices::Health::Unknown);
        assert!(model.session_states().iter().all(|(_, state)| state == "?"));
        assert_eq!(model.error().unwrap().0, "metrics");

        model.apply(Update::Alerts(Ok(vec![alert(
            "srl1",
            "BgpSessionNotUp",
            "2026-11-09T13:53:32Z",
        )])));
        assert_eq!(model.device_rows()[0].alerts, Some((1, false)));

        model.apply(Update::Stopped("alerts".to_string()));

        assert_eq!(model.device_rows()[0].alerts, None);
        assert_eq!(model.alerts().len(), 1);
        assert_eq!(model.error().unwrap().0, "metrics");

        assert!(model.device_logs().unwrap().2);

        model.apply(Update::Stopped("logs".to_string()));

        assert!(!model.device_logs().unwrap().2);
        assert_eq!(model.error().unwrap().0, "metrics");
    }

    #[test]
    fn the_screen_matches_the_metric_and_the_device_label_named_in_nobs_toml() {
        let dir = fixture("env-one");
        let text = fs::read_to_string(dir.join("nobs.toml")).unwrap();
        let renamed_toml = format!(
            "{text}[observability.names]\ndevice = \"host\"\n[observability.names.bgp]\nmetric = \"bgp_state\"\n"
        );
        let environment =
            nobs_core::environment::read_environment(&renamed_toml, "env-one").unwrap();
        let mut model = devices_model(Located {
            dir,
            kind: Kind::Environment(environment),
        });
        let renamed: Vec<Sample> = peer_samples(1.0)
            .into_iter()
            .map(|mut sample| {
                let device = sample.labels.remove("device").unwrap();
                sample.labels.insert("host".to_string(), device);
                sample
                    .labels
                    .insert("__name__".to_string(), "bgp_state".to_string());
                sample
            })
            .collect();

        model.apply(Update::Metrics(Ok(peer_samples(1.0))));
        let with_workshop_names = model.device_rows()[0].health;
        model.apply(Update::Metrics(Ok(renamed)));

        assert_eq!(with_workshop_names, devices::Health::Down);
        assert_eq!(model.device_rows()[0].health, devices::Health::Ok);
        assert!(model
            .session_states()
            .iter()
            .all(|(_, state)| state == "up"));
        assert_eq!(model.device_rows()[1].alerts, Some((0, false)));
    }

    #[test]
    fn the_sot_word_is_the_backend_of_every_folder_and_none_without_a_data_file() {
        let header = |located: Located, source: Option<Arc<dyn SourceOfTruth>>| {
            let own = Stack {
                path: located.dir.clone(),
                ..stack("autocon5", &[])
            };
            let model = Model::new(Start {
                nodes: located.nodes(),
                topology: Some(located.topology()),
                backend: Some(located.environment().sot.backend),
                lab: Some(located),
                source,
                chooser: false,
                ..start(vec![own])
            });
            place_and_sot(&model)
        };
        assert!(header(environment_located("file"), None).ends_with("sot file"));
        let lab = fixture("labcli-example");
        let located = locate(&lab, Some(&lab)).unwrap();
        assert!(header(located, None).ends_with("sot file"));
        assert!(header(environment_located("infrahub"), None).ends_with("sot infrahub"));
        let book = fixture("book-lab");
        let located = locate(&book, Some(&book)).unwrap();
        let source = lab_vars_source("book-lab/containerlab/lab_vars.yml");
        assert!(header(located, Some(source)).ends_with("sot file"));
        let bare = Scratch::new("no-data-file", "");
        fs::write(bare.0.join("docker-compose.yml"), "services: {}\n").unwrap();
        let located = locate(&bare.0, Some(&bare.0)).unwrap();
        let empty = lab_vars::LabVars {
            devices: Vec::new(),
        };
        let source: Arc<dyn SourceOfTruth> = Arc::new(Fixed::from_lab_vars(&empty));
        let shown = header(located, Some(source));
        assert!(
            shown.starts_with("lab ") && shown.ends_with("  sot none"),
            "{shown}"
        );
    }

    #[test]
    fn a_failed_prometheus_poll_shows_question_marks_and_its_success_clears_its_own_error() {
        let mut model = devices_model(environment_located("infrahub"));
        assert_eq!(model.device_rows()[1].alerts, Some((1, false)));

        model.apply(Update::Metrics(Ok(peer_samples(1.0))));
        assert_eq!(model.device_rows()[0].health, devices::Health::Ok);

        model.apply(Update::Metrics(Err("cannot reach http://x".to_string())));
        assert_eq!(model.device_rows()[0].health, devices::Health::Unknown);
        let (source, text, _) = model.error().unwrap();
        assert_eq!(source, "metrics");
        assert!(text.contains("cannot reach"), "{text}");

        model.apply(Update::Metrics(Ok(peer_samples(1.0))));
        assert_eq!(model.device_rows()[0].health, devices::Health::Ok);
        assert_eq!(model.error(), None);

        model.apply(Update::Alerts(Err("cannot reach http://a".to_string())));
        assert_eq!(model.device_rows()[0].alerts, None);
        assert_eq!(model.alerts().len(), 1);
        assert!(!model.alerts_ok());
        model.apply(Update::Metrics(Ok(peer_samples(1.0))));
        assert_eq!(model.error().unwrap().0, "alerts");
        model.apply(Update::Alerts(Ok(Vec::new())));
        assert_eq!(model.error(), None);
    }

    #[test]
    fn the_found_kinds_follow_each_metrics_answer_and_stay_after_an_error() {
        let mut model = devices_model(environment_located("infrahub"));
        assert!(model.found().is_empty());

        model.apply(Update::Metrics(Ok(peer_samples(1.0))));
        assert_eq!(model.found(), [names::Kind::Bgp]);

        model.apply(Update::Metrics(Err("cannot reach http://x".to_string())));
        assert_eq!(model.found(), [names::Kind::Bgp]);

        model.apply(Update::Metrics(Ok(Vec::new())));
        assert!(model.found().is_empty());
    }

    #[test]
    fn the_session_states_follow_the_intended_sessions_and_show_question_marks_without_prometheus()
    {
        let mut model = devices_model(environment_located("infrahub"));
        let states = |model: &Model| -> Vec<(String, String)> {
            model
                .session_states()
                .into_iter()
                .map(|(session, state)| (session.peer, state))
                .collect()
        };
        let pair = |peer: &str, state: &str| (peer.to_string(), state.to_string());
        assert_eq!(states(&model).len(), 3);
        assert!(states(&model).iter().all(|(_, state)| state == "?"));

        let mut samples = peer_samples(1.0);
        samples[2].value = 5.0;
        model.apply(Update::Metrics(Ok(samples)));
        assert_eq!(
            states(&model),
            [
                pair("10.1.2.2", "up"),
                pair("10.1.7.2", "up"),
                pair("10.1.99.2", "active")
            ]
        );

        model.apply(Update::Metrics(Ok(Vec::new())));
        assert!(states(&model).iter().all(|(_, state)| state == "—"));

        model.apply(Update::Metrics(Err("cannot reach http://x".to_string())));
        assert_eq!(
            states(&model),
            [
                pair("10.1.2.2", "?"),
                pair("10.1.7.2", "?"),
                pair("10.1.99.2", "?")
            ]
        );
    }

    #[test]
    fn moving_to_another_device_clears_its_logs_and_a_repeated_log_line_shows_once() {
        let mut model = devices_model(environment_located("infrahub"));
        assert_eq!(model.selected_device().unwrap().name, "srl1");
        let first = vec![
            log_line(1, "link down"),
            log_line(2, r#"{"message":"bgp idle"}"#),
        ];
        let second = vec![
            log_line(2, r#"{"message":"bgp idle"}"#),
            log_line(3, "bgp up"),
        ];

        model.apply(Update::DeviceLogs("srl1".to_string(), Ok(first)));
        model.apply(Update::DeviceLogs("srl1".to_string(), Ok(second)));

        let (name, lines, following, _) = model.device_logs().unwrap();
        let texts: Vec<&str> = lines.iter().map(|(_, text)| *text).collect();
        assert_eq!(name, "srl1");
        assert_eq!(texts, ["bgp up", "bgp idle", "link down"]);
        assert!(following);

        model.apply(Update::DeviceLogs(
            "srl2".to_string(),
            Ok(vec![log_line(4, "other")]),
        ));
        assert_eq!(model.device_logs().unwrap().1.len(), 3);

        assert_eq!(
            ch(&mut model, 'j'),
            [Command::SelectDevice("srl2".to_string())]
        );
        let (name, lines, _, _) = model.device_logs().unwrap();
        assert_eq!(name, "srl2");
        assert!(lines.is_empty());

        model.apply(Update::DeviceLogs(
            "srl1".to_string(),
            Ok(vec![log_line(5, "late")]),
        ));
        assert!(model.device_logs().unwrap().1.is_empty());
    }

    #[test]
    fn device_logs_for_a_device_that_is_not_selected_remove_the_loki_error() {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::DeviceLogs(
            "srl1".to_string(),
            Err("loki down".to_string()),
        ));
        assert_eq!(model.error().unwrap().0, "logs");

        model.apply(Update::DeviceLogs(
            "srl2".to_string(),
            Ok(vec![log_line(1, "other")]),
        ));

        assert_eq!(model.error(), None);
        assert!(model.device_logs().unwrap().1.is_empty());
    }

    #[test]
    fn rcas_for_a_device_that_is_not_selected_remove_the_loki_error() {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Rcas(
            "srl1".to_string(),
            Err("loki down".to_string()),
        ));
        assert_eq!(model.error().unwrap().0, "logs");

        model.apply(Update::Rcas("srl2".to_string(), Ok(vec![])));

        assert_eq!(model.error(), None);
    }

    #[test]
    fn rcas_for_a_device_that_is_not_selected_are_not_held() {
        let mut model = devices_model(environment_located("infrahub"));
        assert_eq!(model.selected_device().unwrap().name, "srl1");

        model.apply(Update::Rcas(
            "srl2".to_string(),
            Ok(vec![log_line(1, "other")]),
        ));

        assert!(model.rcas.is_empty());
    }

    fn follow_lab(commands: &[Command]) -> Vec<bool> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::FollowLab(on) => Some(*on),
                _ => None,
            })
            .collect()
    }

    fn lab_lines(model: &Model) -> Vec<(&str, &str)> {
        model
            .lab_logs
            .shown()
            .into_iter()
            .map(|held| (held.device.as_str(), held.shown.as_str()))
            .collect()
    }

    fn labelled(pairs: &[(&str, &str)], nanoseconds: i64, text: &str) -> (Labels, Line) {
        (map(pairs), log_line(nanoseconds, text))
    }

    #[test]
    fn the_logs_view_shown_and_following_sends_follow_lab_once_and_a_pause_stops_it() {
        let mut model = observability_model(Vec::new());
        assert_eq!(follow_lab(&model.ask_changes()), [false; 0]);

        model.view = Tab::Logs;
        assert_eq!(follow_lab(&model.ask_changes()), [true]);
        assert_eq!(follow_lab(&model.ask_changes()), [false; 0]);

        model.lab_logs.following = false;
        assert_eq!(follow_lab(&model.ask_changes()), [false]);
        assert_eq!(follow_lab(&model.ask_changes()), [false; 0]);
    }

    #[test]
    fn the_logs_view_in_another_workbench_sends_no_follow_lab_and_leaving_it_sends_false() {
        let mut model = devices_model(environment_located("infrahub"));
        model.view = Tab::Logs;
        assert_eq!(follow_lab(&model.ask_changes()), [false; 0]);

        ch(&mut model, '3');
        assert_eq!(follow_lab(&model.ask_changes()), [true]);

        ch(&mut model, '1');
        assert_eq!(follow_lab(&model.ask_changes()), [false]);
    }

    #[test]
    fn a_lab_line_without_a_device_is_not_kept() {
        let mut model = observability_model(Vec::new());

        model.apply(Update::LabLogs(Ok(vec![
            labelled(&[("device", "srl1"), ("job", "lab")], 3, "bgp up"),
            labelled(&[("job", "lab")], 2, "no device"),
            labelled(&[("device", "other")], 1, "link down"),
        ])));

        assert_eq!(
            lab_lines(&model),
            [("srl1", "bgp up"), ("other", "link down")]
        );
    }

    #[test]
    fn a_lab_answer_while_paused_adds_no_line() {
        let mut model = observability_model(Vec::new());
        model.lab_logs.following = false;

        model.apply(Update::LabLogs(Ok(vec![labelled(
            &[("device", "srl1")],
            1,
            "late",
        )])));
        assert_eq!(lab_lines(&model), []);

        model.lab_logs.following = true;
        model.apply(Update::LabLogs(Ok(vec![labelled(
            &[("device", "srl1")],
            2,
            "new",
        )])));
        assert_eq!(lab_lines(&model), [("srl1", "new")]);
    }

    #[test]
    fn a_lab_answer_while_the_logs_service_is_not_asked_is_dropped() {
        let lab = environment_located("infrahub");
        let own = own_row(&lab);
        let mut model = Model::new(Start {
            lab: Some(lab),
            chooser: false,
            ..start(vec![own])
        });
        assert_eq!(model.reach(status::Service::Logs), Reach::Unknown);

        model.apply(Update::LabLogs(Ok(vec![labelled(
            &[("device", "srl1")],
            1,
            "bgp up",
        )])));

        assert_eq!(lab_lines(&model), []);
    }

    #[test]
    fn the_lab_lines_go_when_the_logs_service_goes_and_when_another_stack_is_selected() {
        let answer = || Update::LabLogs(Ok(vec![labelled(&[("device", "srl1")], 1, "bgp up")]));
        let mut model = observability_model(Vec::new());

        model.apply(answer());
        assert_eq!(lab_lines(&model), [("srl1", "bgp up")]);
        model.forget(status::Service::Logs);
        assert_eq!(lab_lines(&model), []);

        model.apply(answer());
        assert_eq!(lab_lines(&model), [("srl1", "bgp up")]);
        model.select(0);
        assert_eq!(lab_lines(&model), []);
    }

    const LAB_LINES: [(&str, i64, &str); 4] = [
        ("srl1", 4, "bgp up"),
        ("other", 3, "link down"),
        ("srl2", 2, "bgp down"),
        ("srl1", 1, "link up"),
    ];

    fn logs_view() -> Model {
        let mut model = observability_model(Vec::new());
        model.apply(Update::LabLogs(Ok(LAB_LINES
            .iter()
            .map(|(device, nanoseconds, text)| labelled(&[("device", device)], *nanoseconds, text))
            .collect())));
        ch(&mut model, ']');
        model
    }

    fn marked(model: &Model) -> Option<(&str, &str)> {
        let (rows, _, row, _) = model.lab_logs();
        row.map(|at| (rows[at].1, rows[at].2))
    }

    pub(crate) fn pick_stack(model: &mut Model, row: char) -> Vec<Command> {
        ch(model, 'e');
        ch(model, row);
        code(model, KeyCode::Enter)
    }

    pub(crate) fn filtered(model: &mut Model, text: &str) {
        ch(model, '/');
        typed(model, text);
        code(model, KeyCode::Enter);
    }

    fn unfiltered(model: &mut Model) {
        ch(model, '/');
        code(model, KeyCode::Esc);
    }

    #[test]
    fn the_pause_marks_the_newest_shown_line() {
        let mut model = logs_view();
        assert_eq!(marked(&model), None);

        ch(&mut model, 'f');

        assert!(!model.lab_logs().1);
        assert_eq!(marked(&model), Some(("srl1", "bgp up")));
    }

    #[test]
    fn following_shows_no_marker() {
        let mut model = logs_view();
        ch(&mut model, 'k');
        assert_eq!(marked(&model), None);
        ch(&mut model, 'f');
        ch(&mut model, 'j');

        ch(&mut model, 'f');

        assert!(model.lab_logs().1);
        assert_eq!(marked(&model), None);
        assert_eq!(model.lab_mark, None);
    }

    #[test]
    fn j_and_k_move_the_marker_by_one_line() {
        let mut model = logs_view();
        ch(&mut model, 'f');

        ch(&mut model, 'j');
        assert_eq!(marked(&model), Some(("other", "link down")));
        code(&mut model, KeyCode::Down);
        assert_eq!(marked(&model), Some(("srl2", "bgp down")));
        ch(&mut model, 'k');
        assert_eq!(marked(&model), Some(("other", "link down")));
        code(&mut model, KeyCode::Up);
        assert_eq!(marked(&model), Some(("srl1", "bgp up")));
    }

    #[test]
    fn the_marker_stops_at_the_ends() {
        let mut model = logs_view();
        ch(&mut model, 'f');

        ch(&mut model, 'k');
        assert_eq!(marked(&model), Some(("srl1", "bgp up")));
        typed(&mut model, "jjjj");
        assert_eq!(marked(&model), Some(("srl1", "link up")));
    }

    #[test]
    fn a_filter_that_keeps_the_marked_line_keeps_it() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');

        filtered(&mut model, "link");

        assert_eq!(marked(&model), Some(("other", "link down")));
        assert_eq!(model.lab_logs().2, Some(0));
    }

    #[test]
    fn a_filter_that_hides_the_marked_line_marks_the_newest_shown() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');

        filtered(&mut model, "bgp");

        assert_eq!(marked(&model), Some(("srl1", "bgp up")));
        assert_eq!(
            model.lab_mark,
            Some(("srl1".to_string(), log_line(4, "bgp up")))
        );
    }

    #[test]
    fn the_line_marked_under_a_filter_stays_marked_when_it_is_cleared() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        filtered(&mut model, "link");
        assert_eq!(marked(&model), Some(("other", "link down")));
        ch(&mut model, 'j');
        assert_eq!(marked(&model), Some(("srl1", "link up")));

        unfiltered(&mut model);

        assert_eq!(marked(&model), Some(("srl1", "link up")));
        assert_eq!(model.lab_logs().2, Some(3));
    }

    #[test]
    fn an_answer_while_paused_keeps_the_lines_and_the_marked_line() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');

        model.apply(Update::LabLogs(Ok(vec![labelled(
            &[("device", "srl1")],
            5,
            "late",
        )])));

        assert_eq!(model.lab_logs().0.len(), 4);
        assert_eq!(marked(&model), Some(("other", "link down")));
    }

    #[test]
    fn a_failed_answer_keeps_the_marked_line() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');

        model.apply(Update::LabLogs(Err("refused".to_string())));
        assert_eq!(model.reach(status::Service::Logs), Reach::NoAnswer);
        assert_eq!(marked(&model), Some(("other", "link down")));
        ch(&mut model, 'x');

        assert_eq!(model.reach(status::Service::Logs), Reach::Answers);
        assert_eq!(model.lab_logs().0.len(), 4);
        assert_eq!(marked(&model), Some(("other", "link down")));
    }

    #[test]
    fn a_new_window_while_paused_sends_no_request() {
        let mut model = logs_view();
        model.ask_changes();
        ch(&mut model, 'f');
        ch(&mut model, 'j');
        assert_eq!(follow_lab(&model.ask_changes()), [false]);

        ch(&mut model, '1');
        code(&mut model, KeyCode::Enter);
        typed(&mut model, "]]");
        assert_eq!(model.tab(), Tab::Timeline);
        let mut sent = ch(&mut model, '+');
        assert_eq!(sent, [Command::Window(WINDOW_MINUTES * 2)]);
        sent.extend(model.ask_changes());
        sent.extend(ch(&mut model, '3'));
        sent.extend(model.ask_changes());

        assert_eq!(follow_lab(&sent), [false; 0]);
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(marked(&model), Some(("other", "link down")));
        ch(&mut model, 'f');
        assert_eq!(follow_lab(&model.ask_changes()), [true]);
    }

    #[test]
    fn the_stack_down_leaves_no_marked_line() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');
        let names: Vec<&str> = SERVICES.iter().map(|row| row.compose).collect();

        model.apply(Update::Services(0, defined(&names), Ok(Vec::new())));
        assert_eq!(model.reach(status::Service::Logs), Reach::StackDown);
        assert_eq!(marked(&model), None);
        model.apply(every_service_up(0));
        model.apply(Update::LabLogs(Ok(vec![labelled(
            &[("device", "srl1")],
            5,
            "new",
        )])));

        assert_eq!(model.reach(status::Service::Logs), Reach::Answers);
        let (rows, following, row, held) = model.lab_logs();
        assert_eq!((rows.len(), following, row, held), (0, false, None, None));
    }

    #[test]
    fn the_marked_line_is_kept_across_the_views() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');

        ch(&mut model, '[');
        assert_eq!(model.tab(), Tab::Alerts);
        ch(&mut model, ']');

        assert_eq!(model.tab(), Tab::Logs);
        assert!(!model.lab_logs().1);
        assert_eq!(marked(&model), Some(("other", "link down")));
    }

    #[test]
    fn the_marked_line_is_kept_across_the_workbenches() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');
        model.ask_changes();

        let mut sent = ch(&mut model, '1');
        sent.extend(model.ask_changes());
        sent.extend(ch(&mut model, '3'));
        sent.extend(model.ask_changes());

        assert_eq!(follow_lab(&sent), [false; 0]);
        assert_eq!(model.tab(), Tab::Logs);
        assert!(!model.lab_logs().1);
        assert_eq!(marked(&model), Some(("other", "link down")));
    }

    #[test]
    fn another_stack_clears_the_lab_lines_and_the_marker() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');

        model.select(0);
        model.ask_changes();

        assert_eq!(model.lab_logs().0.len(), 0);
        assert_eq!(marked(&model), None);
        assert_eq!(model.lab_mark, None);
    }

    #[test]
    fn a_stopped_poller_pauses_the_view() {
        let mut model = logs_view();
        model.ask_changes();

        let sent = model.apply(Update::Stopped("logs".to_string()));

        assert_eq!(follow_lab(&sent), [false]);
        assert!(!model.lab_logs().1);
        assert_eq!(marked(&model), Some(("srl1", "bgp up")));
    }

    #[test]
    fn a_filter_that_hides_every_line_keeps_the_marked_line() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');

        filtered(&mut model, "nowhere");
        assert_eq!(marked(&model), None);
        unfiltered(&mut model);

        assert_eq!(marked(&model), Some(("other", "link down")));
    }

    #[test]
    fn f_does_nothing_where_the_view_cannot_pause() {
        let mut model = logs_view();
        let names: Vec<&str> = SERVICES.iter().map(|row| row.compose).collect();
        model.apply(Update::Services(0, defined(&names), Ok(Vec::new())));
        assert_eq!(model.reach(status::Service::Logs), Reach::StackDown);

        ch(&mut model, 'f');

        assert!(model.lab_logs().1);
    }

    #[test]
    fn without_an_answer_a_paused_view_neither_opens_a_device_nor_moves_the_marker() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        typed(&mut model, "jj");
        model.apply(Update::LabLogs(Err("refused".to_string())));
        assert_eq!(model.reach(status::Service::Logs), Reach::NoAnswer);

        assert_eq!(code(&mut model, KeyCode::Enter), []);
        ch(&mut model, 'j');

        assert_eq!(model.workbench(), Workbench::Observability);
        assert_eq!(marked(&model), Some(("srl2", "bgp down")));
    }

    #[test]
    fn brackets_move_between_the_views_both_ways() {
        let mut model = observability_model(Vec::new());
        assert_eq!(model.tab(), Tab::Alerts);

        let mut views = Vec::new();
        for key in "]]][[[".chars() {
            assert_eq!(ch(&mut model, key), []);
            views.push(model.tab());
        }

        assert_eq!(
            views,
            [
                Tab::Logs,
                Tab::Metrics,
                Tab::Alerts,
                Tab::Metrics,
                Tab::Logs,
                Tab::Alerts
            ]
        );
    }

    #[test]
    fn the_workbench_remembers_the_metrics_view() {
        let mut model = devices_model(environment_located("infrahub"));
        typed(&mut model, "3[");
        assert_eq!(model.tab(), Tab::Metrics);

        typed(&mut model, "13");

        assert_eq!(model.workbench(), Workbench::Observability);
        assert_eq!(model.tab(), Tab::Metrics);
    }

    fn named(names: &[&str]) -> Update {
        let device = environment_source().devices().unwrap().remove(0);
        Update::Devices(Ok(names
            .iter()
            .map(|name| Device {
                name: name.to_string(),
                ..device.clone()
            })
            .collect()))
    }

    fn metrics_view(names: &[&str]) -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(named(names));
        typed(&mut model, "3[");
        model
    }

    fn marked_device(model: &Model) -> Option<&str> {
        model
            .marked_metrics_device()
            .map(|index| model.devices()[index].name.as_str())
    }

    fn row_names(model: &Model) -> Vec<String> {
        model
            .metrics_rows()
            .into_iter()
            .map(|row| row.name)
            .collect()
    }

    #[test]
    fn the_first_opening_marks_the_first_row() {
        let model = metrics_view(&["srl1", "srl2", "srl3"]);

        assert_eq!(marked_device(&model), Some("srl1"));
        assert_eq!(model.marked_metrics_row(), Some(0));
    }

    #[test]
    fn j_and_k_move_the_marker_to_the_next_and_the_previous_device() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);

        ch(&mut model, 'j');
        assert_eq!(marked_device(&model), Some("srl2"));
        code(&mut model, KeyCode::Down);
        assert_eq!(marked_device(&model), Some("srl3"));
        ch(&mut model, 'k');
        assert_eq!(marked_device(&model), Some("srl2"));
        code(&mut model, KeyCode::Up);
        assert_eq!(marked_device(&model), Some("srl1"));
    }

    #[test]
    fn j_on_the_last_device_and_k_on_the_first_keep_the_marker() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);

        ch(&mut model, 'k');
        assert_eq!(marked_device(&model), Some("srl1"));
        typed(&mut model, "jjjj");

        assert_eq!(marked_device(&model), Some("srl3"));
    }

    #[test]
    fn a_filter_that_hides_the_marked_device_marks_the_first_shown_and_keeps_it() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);
        ch(&mut model, 'j');

        filtered(&mut model, "3");

        assert_eq!(row_names(&model), ["srl3"]);
        assert_eq!(marked_device(&model), Some("srl3"));
        assert_eq!(model.kept_device.as_deref(), Some("srl3"));
    }

    #[test]
    fn the_device_marked_under_a_filter_stays_marked_when_it_is_cleared() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);
        ch(&mut model, 'j');
        filtered(&mut model, "3");

        unfiltered(&mut model);

        assert_eq!(row_names(&model), ["srl1", "srl2", "srl3"]);
        assert_eq!(marked_device(&model), Some("srl3"));
    }

    #[test]
    fn a_filter_that_hides_every_device_marks_none_keeps_the_name_and_enter_does_nothing() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);
        ch(&mut model, 'j');

        filtered(&mut model, "nowhere");

        assert_eq!(marked_device(&model), None);
        assert_eq!(model.kept_device.as_deref(), Some("srl2"));
        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(model.workbench(), Workbench::Observability);
        unfiltered(&mut model);
        assert_eq!(marked_device(&model), Some("srl2"));
    }

    #[test]
    fn a_new_device_list_keeps_the_marked_device_at_its_new_place() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);
        ch(&mut model, 'j');

        model.apply(named(&["srl2", "srl3", "srl1"]));

        assert_eq!(marked_device(&model), Some("srl2"));
        assert_eq!(model.marked_metrics_row(), Some(0));
    }

    #[test]
    fn a_new_device_list_without_the_marked_device_marks_the_first_row_and_keeps_it() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);
        ch(&mut model, 'j');

        model.apply(named(&["srl1", "srl3"]));

        assert_eq!(marked_device(&model), Some("srl1"));
        assert_eq!(model.kept_device.as_deref(), Some("srl1"));
    }

    #[test]
    fn an_answer_a_failed_answer_and_a_forgotten_answer_keep_the_marked_device() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);
        ch(&mut model, 'j');

        model.apply(Update::Metrics(Ok(peer_samples(1.0))));
        assert_eq!(marked_device(&model), Some("srl2"));
        model.apply(Update::Metrics(Err("refused".to_string())));
        assert_eq!(marked_device(&model), Some("srl2"));
        model.forget(status::Service::Metrics);
        model.ask_changes();

        assert_eq!(marked_device(&model), Some("srl2"));
    }

    #[test]
    fn the_marked_device_is_kept_across_the_views() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);
        ch(&mut model, 'j');

        typed(&mut model, "][[");
        assert_eq!(model.tab(), Tab::Logs);
        ch(&mut model, '[');
        assert_eq!(model.tab(), Tab::Alerts);
        ch(&mut model, '[');

        assert_eq!(model.tab(), Tab::Metrics);
        assert_eq!(marked_device(&model), Some("srl2"));
    }

    #[test]
    fn the_marked_device_is_kept_across_the_workbenches() {
        let mut model = metrics_view(&["srl1", "srl2", "srl3"]);
        ch(&mut model, 'j');

        code(&mut model, KeyCode::Enter);
        assert_eq!(model.workbench(), Workbench::Devices);
        model.apply(named(&["srl3", "srl1", "srl2"]));
        ch(&mut model, '3');
        assert_eq!(marked_device(&model), Some("srl2"));
        typed(&mut model, "13");

        assert_eq!(model.tab(), Tab::Metrics);
        assert_eq!(marked_device(&model), Some("srl2"));
    }

    #[test]
    fn every_device_has_a_row_in_the_order_of_the_devices_list() {
        let mut model = metrics_view(&["srl3", "srl1", "srl2"]);

        model.apply(Update::Metrics(Ok(peer_samples(1.0))));

        let rows = model.metrics_rows();
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["srl3", "srl1", "srl2"]);
        assert!(rows[0].no_data);
        assert!(!rows[1].no_data);
    }

    #[test]
    fn enter_opens_the_marked_device_on_its_interfaces_tab() {
        let mut model = metrics_view(&["srl1", "srl2"]);
        ch(&mut model, 'j');
        assert!(key_line(&model, 100)[0].contains("Enter open the device"));

        let sent = code(&mut model, KeyCode::Enter);

        assert_eq!(
            sent,
            [
                Command::SelectDevice("srl2".to_string()),
                Command::OpenTab(Tab::Interfaces)
            ]
        );
        assert_eq!(model.workbench(), Workbench::Devices);
        assert_eq!(model.selected_device().unwrap().name, "srl2");
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Interfaces));
    }

    #[test]
    fn with_no_row_enter_does_nothing_and_is_not_offered() {
        let mut filtered_out = metrics_view(&["srl1", "srl2"]);
        filtered(&mut filtered_out, "nowhere");
        let mut without_metrics = metrics_view(&["srl1", "srl2"]);
        without_metrics.apply(Update::Services(
            0,
            defined(&["alertmanager"]),
            Ok(vec![row("alertmanager", RUNNING)]),
        ));
        assert_eq!(
            without_metrics.reach(status::Service::Metrics),
            Reach::NotInLab
        );

        for mut model in [filtered_out, without_metrics] {
            assert!(!key_line(&model, 100)[0].contains("Enter"));
            assert_eq!(code(&mut model, KeyCode::Enter), []);
            assert_eq!(model.workbench(), Workbench::Observability);
        }
    }

    #[test]
    fn the_metrics_filter_reads_q_as_a_letter() {
        let mut model = metrics_view(&["srl1", "srl2"]);

        ch(&mut model, '/');
        assert!(model.typing());
        assert_eq!(ch(&mut model, 'q'), []);

        assert!(!model.quit());
        assert_eq!(model.typed_filter(), Some("q"));
    }

    #[test]
    fn the_health_cell_still_says_down_for_a_device_without_values() {
        let mut model = metrics_view(&["srl1", "srl2"]);

        model.apply(Update::Metrics(Ok(peer_samples(1.0))));

        assert_eq!(model.device_rows()[1].health, devices::Health::Down);
        assert!(model.metrics_rows()[1].no_data);
    }

    #[test]
    fn o_keeps_its_meaning_in_the_logs_view_of_the_observability_workbench() {
        let mut model = logs_view();

        ch(&mut model, 'o');
        model.set_run_view(None);
        assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Logs));
        ch(&mut model, 'o');
        model.set_run_view(measured(0, 0));
        assert_eq!((model.focus(), model.tab()), (Focus::Run, Tab::Logs));
        ch(&mut model, 'o');
        assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Logs));
    }

    #[test]
    fn enter_opens_the_marked_device_on_its_logs_tab() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        typed(&mut model, "jj");

        let sent = code(&mut model, KeyCode::Enter);

        assert_eq!(
            sent,
            [
                Command::SelectDevice("srl2".to_string()),
                Command::OpenTab(Tab::Logs)
            ]
        );
        assert_eq!(model.workbench(), Workbench::Devices);
        assert_eq!(model.selected_device().unwrap().name, "srl2");
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Logs));
        ch(&mut model, '3');
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(marked(&model), Some(("srl2", "bgp down")));
    }

    #[test]
    fn enter_does_nothing_while_following() {
        let mut model = logs_view();

        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(model.workbench(), Workbench::Observability);
    }

    #[test]
    fn enter_does_nothing_on_a_device_outside_the_lab() {
        let mut model = logs_view();
        ch(&mut model, 'f');
        ch(&mut model, 'j');
        assert_eq!(marked(&model), Some(("other", "link down")));

        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(model.workbench(), Workbench::Observability);
    }

    #[test]
    fn the_observability_workbench_opens_on_the_alerts_the_first_time() {
        let mut devices = devices_model(environment_located("infrahub"));
        code(&mut devices, KeyCode::Enter);
        typed(&mut devices, "]]");
        let sent = ch(&mut devices, '3');
        assert_eq!(sent, [Command::OpenTab(Tab::Overview)]);
        assert_eq!(devices.tab(), Tab::Alerts);
        assert_eq!(follow_lab(&devices.ask_changes()), [false; 0]);
        ch(&mut devices, '1');
        assert_eq!(devices.tab(), Tab::Timeline);

        let mut services = logs_open("grafana");
        assert_eq!(ch(&mut services, '3'), []);
        assert_eq!(services.tab(), Tab::Alerts);

        let mut book = book_model();
        assert_eq!(ch(&mut book, '4'), []);
        assert_eq!(book.tab(), Tab::Alerts);
        ch(&mut book, ']');
        assert_eq!(follow_lab(&book.ask_changes()), [true]);
        assert_eq!(ch(&mut book, '3'), []);
        assert_eq!(book.workbench(), Workbench::Lab);
        assert_eq!(follow_lab(&book.ask_changes()), [false]);
    }

    #[test]
    fn the_observability_workbench_opens_on_the_view_it_was_left_on() {
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, '3');
        ch(&mut model, ']');
        assert_eq!(follow_lab(&model.ask_changes()), [true]);
        ch(&mut model, '1');
        assert_eq!(follow_lab(&model.ask_changes()), [false]);

        assert_eq!(ch(&mut model, '3'), [Command::OpenTab(Tab::Overview)]);
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(follow_lab(&model.ask_changes()), [true]);
        assert_eq!(ch(&mut model, '3'), []);
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(follow_lab(&model.ask_changes()), [false; 0]);
    }

    #[test]
    fn a_visit_to_the_observability_workbench_keeps_the_device_tab() {
        let labs: [(fn() -> Model, char); 2] = [
            (|| devices_model(environment_located("infrahub")), '3'),
            (lab_devices_model, '4'),
        ];
        for (build, key) in labs {
            for tab in [Tab::Logs, Tab::Timeline] {
                let mut model = build();
                code(&mut model, KeyCode::Enter);
                while model.tab() != tab {
                    ch(&mut model, ']');
                }
                let device = model.selected_device().unwrap().name.clone();

                assert_eq!(ch(&mut model, key), [Command::OpenTab(Tab::Overview)]);
                ch(&mut model, ']');
                assert_eq!(follow_lab(&model.ask_changes()), [true]);
                let sent = ch(&mut model, '1');

                assert_eq!(
                    sent,
                    [Command::SelectDevice(device), Command::OpenTab(tab)],
                    "{key} {tab:?}"
                );
                assert_eq!(model.tab(), tab);
                assert_eq!(follow_lab(&model.ask_changes()), [false]);
            }
        }
    }

    #[test]
    fn a_visit_to_the_observability_workbench_keeps_the_services_tab() {
        let mut model = logs_open("grafana");
        assert_eq!(model.tab(), Tab::Logs);

        assert_eq!(ch(&mut model, '3'), []);
        ch(&mut model, ']');
        assert_eq!(follow_lab(&model.ask_changes()), [true]);
        assert_eq!(ch(&mut model, '2'), []);

        assert_eq!(model.workbench(), Workbench::Services);
        assert_eq!(model.tab(), Tab::Logs);
        assert_eq!(follow_lab(&model.ask_changes()), [false]);

        let mut sonda = opened(&["a"]);
        with_services(&mut sonda, &["sonda-server"]);
        code(&mut sonda, KeyCode::Enter);
        ch(&mut sonda, '[');
        assert_eq!(sonda.tab(), Tab::Sonda);
        ch(&mut sonda, '3');
        ch(&mut sonda, '2');
        assert_eq!(sonda.tab(), Tab::Sonda);
    }

    fn os(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    fn nobs(args: &[&str]) -> Command {
        Command::Run {
            program: PathBuf::from("/bin/nobs"),
            args: os(args),
            login: Login::default(),
            allowed: granted(),
        }
    }

    pub(crate) fn book_model() -> Model {
        let dir = fixture("book-lab");
        let located = locate(&dir, Some(&dir)).unwrap();
        let stacks = stacks(Some(&located), vec![]).unwrap();
        Model::new(Start {
            nodes: located.nodes(),
            topology: Some(located.topology()),
            lab: Some(located),
            home: Workbench::Lab,
            chooser: false,
            ..start(stacks)
        })
    }

    fn book_dir() -> String {
        fixture("book-lab").to_string_lossy().into_owned()
    }

    fn running(model: &mut Model) {
        ch(model, 'u');
        ch(model, 'y');
    }

    fn state(model: &Model) -> RunState {
        model.run().unwrap().state
    }

    #[test]
    fn y_after_each_action_key_runs_nobs_with_the_folder_and_the_words() {
        let ws = "/ws/nobs-t-packt";
        for (typed, word, asks) in [('u', "up", false), ('d', "down", true)] {
            let mut model = opened(&["nobs-t-packt"]);
            let mut commands = ch(&mut model, typed);
            if asks {
                assert_eq!(commands, []);
                commands = ch(&mut model, 'y');
            }
            assert_eq!(commands, [nobs(&["--environment", ws, word, "--yes"])]);
            assert!(model.run_pane());
            assert_eq!(model.question(), None);
            assert_eq!(model.run().unwrap().words, format!("nobs-t-packt {word}"));
            assert_eq!(state(&model), RunState::Running);
        }
        for (typed, word) in [('R', "reset"), ('p', "preflight")] {
            let mut model = opened(&["nobs-t-packt"]);
            ch(&mut model, typed);
            assert_eq!(
                ch(&mut model, 'y'),
                [nobs(&["--environment", ws, "workshop", word, "--yes"])]
            );
        }

        let one = fixture("env-one").to_string_lossy().into_owned();
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, 'm');
        assert_eq!(
            ch(&mut model, 'y'),
            [nobs(&[
                "--environment",
                &one,
                "maintenance",
                "--yes",
                "-d",
                "srl1",
                "--state"
            ])]
        );

        let lab = book_dir();
        for (typed, word) in [('D', "deploy"), ('X', "destroy")] {
            let mut model = book_model();
            ch(&mut model, typed);
            assert_eq!(
                ch(&mut model, 'y'),
                [nobs(&[
                    "--environment",
                    &lab,
                    "lab",
                    word,
                    "--yes",
                    "--sudo-no-prompt",
                    "-s",
                    "ch1"
                ])]
            );
            assert_eq!(
                model.run().unwrap().words,
                format!("lab {word} --sudo-no-prompt -s{NO_BREAK}ch1")
            );
        }

        let mut model = book_model();
        ch(&mut model, 'P');
        assert_eq!(
            ch(&mut model, 'y'),
            [nobs(&[
                "--environment",
                &lab,
                "lab",
                "purge",
                "--yes",
                "--sudo-no-prompt"
            ])]
        );
    }

    #[test]
    fn any_answer_but_y_runs_nothing_and_leaves_one_notice() {
        for answer in [
            KeyCode::Char('n'),
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Char('q'),
        ] {
            let mut model = opened(&["nobs-t-packt"]);
            ch(&mut model, 'X');

            assert_eq!(code(&mut model, answer), [], "{answer:?}");

            assert_eq!(model.question(), None, "{answer:?}");
            assert!(model.run().is_none(), "{answer:?}");
            assert!(!model.quit(), "{answer:?}");
            assert_eq!(model.notice(), Some("not run: destroy"), "{answer:?}");
        }
    }

    #[test]
    fn an_action_key_while_one_runs_starts_nothing_and_says_which_runs() {
        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);

        assert_eq!(ch(&mut model, 'd'), []);
        assert_eq!(model.question(), None);
        assert_eq!(
            model.notice(),
            Some("one action at a time: nobs-t-packt up is running")
        );
        assert_eq!(ch(&mut model, 'y'), []);
        assert_eq!(model.run().unwrap().words, "nobs-t-packt up");
    }

    #[test]
    fn m_builds_clear_or_state_by_the_flag_and_nothing_in_the_book_lab_or_without_devices() {
        let mut model = devices_model(environment_located("infrahub"));
        let mut devices = environment_source().devices().unwrap();
        devices[0].maintenance = true;
        model.apply(Update::Devices(Ok(devices)));
        ch(&mut model, 'm');
        let question = model.question().unwrap();
        assert_eq!(question.text(), "Clear maintenance on srl1? y/n");
        assert_eq!(
            question.command(),
            Some(
                format!("nobs --environment{NO_BREAK}env-one maintenance --yes -d{NO_BREAK}srl1 --clear")
                    .as_str()
            )
        );
        code(&mut model, KeyCode::Esc);
        ch(&mut model, 'j');
        ch(&mut model, 'm');
        assert_eq!(
            model.question().unwrap().text(),
            "Set maintenance on srl2? y/n"
        );
        assert!(model
            .question()
            .unwrap()
            .command()
            .unwrap()
            .ends_with(&format!("maintenance --yes -d{NO_BREAK}srl2 --state")));

        let mut model = book_model();
        model.apply(Update::Devices(Ok(environment_source().devices().unwrap())));
        ch(&mut model, '1');
        assert_eq!(ch(&mut model, 'm'), []);
        assert_eq!(model.question(), None);
        assert_eq!(ch(&mut model, 'y'), []);

        let mut model = devices_model(environment_located("infrahub"));
        model.apply(Update::Devices(Ok(Vec::new())));
        assert_eq!(ch(&mut model, 'm'), []);
        assert_eq!(model.question(), None);
        assert_eq!(ch(&mut model, 'y'), []);
    }

    #[test]
    fn u_on_a_chapter_with_a_run_going_says_why_and_starts_nothing() {
        let mut model = book_model();
        assert!(!ch(&mut model, 'S').is_empty());
        let words = model.run().unwrap().words.clone();
        ch(&mut model, '2');

        assert_eq!(ch(&mut model, 'u'), []);

        assert_eq!(
            model.notice(),
            Some(
                "u up needs an environment with a nobs.toml; a chapter has its actions in the lab workbench"
            )
        );
        assert_eq!(model.question(), None);
        assert_eq!(model.run().unwrap().words, words);
    }

    #[test]
    fn u_and_d_on_a_stack_that_is_not_an_environment_run_nothing_and_say_why() {
        let mut model = book_model();
        ch(&mut model, '2');
        for (typed, hint) in [('u', "up"), ('d', "down")] {
            assert_eq!(ch(&mut model, typed), []);
            assert_eq!(model.question(), None);
            assert_eq!(
                model.notice(),
                Some(
                    format!(
                        "{typed} {hint} needs an environment with a nobs.toml; a chapter has its actions in the lab workbench"
                    )
                    .as_str()
                )
            );
        }
        assert_eq!(ch(&mut model, 'y'), []);
    }

    #[test]
    fn u_on_a_labcli_lab_or_on_sonda_only_says_only_that_it_is_for_an_environment() {
        let labcli = Stack {
            kind: StackKind::Lab,
            ..stack("netlab", &[])
        };
        for stack in [labcli, sonda_stack()] {
            let kind = stack.kind;
            let mut model = opened_alone(stack);
            code(&mut model, KeyCode::Enter);
            if model.focus() == Focus::Lines {
                code(&mut model, KeyCode::Esc);
                code(&mut model, KeyCode::Esc);
            }

            assert_eq!(ch(&mut model, 'u'), [], "{kind:?}");
            assert_eq!(model.question(), None, "{kind:?}");
            assert_eq!(
                model.notice(),
                Some("u up needs an environment with a nobs.toml"),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn the_first_failing_source_keeps_the_error_row_until_it_answers() {
        let mut model = devices_model(environment_located("infrahub"));
        let first = Instant::now();
        let at = |seconds| first + Duration::from_secs(seconds);
        let fail_in_turn = [
            Update::Alerts(Err("alertmanager one".to_string())),
            Update::Metrics(Err("prometheus one".to_string())),
            Update::Alerts(Err("alertmanager two".to_string())),
            Update::Metrics(Err("prometheus two".to_string())),
        ];
        for (seconds, update) in (0..).zip(fail_in_turn) {
            model.tick(at(seconds), UNIX_EPOCH, (80, 24));
            model.apply(update);
        }

        assert_eq!(model.error(), Some(("alerts", "alertmanager two", at(2))));
        model.apply(Update::Alerts(Ok(Vec::new())));
        assert_eq!(model.error(), Some(("metrics", "prometheus two", at(3))));
        model.tick(at(4), UNIX_EPOCH, (80, 24));
        model.apply(Update::Metrics(Err("prometheus three".to_string())));
        assert_eq!(model.error(), Some(("metrics", "prometheus three", at(4))));
    }

    #[test]
    fn outside_a_lab_the_state_of_every_service_is_read_from_the_selected_stack_only() {
        let mut model = Model::new(start(vec![stack("a", &[]), stack("b", &[]), sonda_stack()]));
        let reach = |model: &Model| {
            [status::Service::Metrics, status::Service::Sonda].map(|service| model.reach(service))
        };

        model.apply(Update::Services(
            1,
            defined(&["prometheus"]),
            Ok(vec![row("prometheus", RUNNING)]),
        ));
        let before_a_answers = reach(&model);
        model.apply(Update::Services(
            0,
            defined(&["prometheus", "sonda-server"]),
            Ok(Vec::new()),
        ));
        let at_a = reach(&model);
        model.ask_changes();
        ch(&mut model, 'j');
        let to_b = model.ask_changes();
        let at_b = reach(&model);
        ch(&mut model, 'j');
        let to_sonda = model.ask_changes();
        let at_sonda = reach(&model);

        assert_eq!(before_a_answers, [Reach::Unknown, Reach::Unknown]);
        assert_eq!(at_a, [Reach::StackDown, Reach::StackDown]);
        assert_eq!(at_b, [Reach::Answers, Reach::NotInLab]);
        assert_eq!(at_sonda, [Reach::NotInLab, Reach::Answers]);
        assert_eq!(to_b, []);
        assert_eq!(to_sonda, []);
    }

    #[test]
    fn a_service_is_had_in_every_state_but_not_in_the_lab() {
        let mut model = Model::new(start(vec![stack("a", &[])]));
        let logs = [Need::Service(status::Service::Logs)];
        let names: Vec<&str> = SERVICES.iter().map(|row| row.compose).collect();
        let seen = |model: &Model| (model.reach(status::Service::Logs), model.has(&logs));
        let mut states = vec![seen(&model)];

        model.apply(Update::Services(0, defined(&names), Ok(Vec::new())));
        states.push(seen(&model));
        model.apply(every_service_up(0));
        states.push(seen(&model));
        model.apply(Update::LabLogs(Err("refused".to_string())));
        states.push(seen(&model));
        model.apply(listing(0, Ok(Vec::new())));
        states.push(seen(&model));

        assert_eq!(
            states,
            [
                (Reach::Unknown, true),
                (Reach::StackDown, true),
                (Reach::Answers, true),
                (Reach::NoAnswer, true),
                (Reach::NotInLab, false),
            ]
        );
    }

    #[test]
    fn any_of_holds_when_one_of_its_needs_holds() {
        let mut model = Model::new(start(vec![stack("a", &[])]));
        let metrics = status::row(status::Service::Metrics).compose;

        model.apply(Update::Services(
            0,
            defined(&[metrics]),
            Ok(vec![row(metrics, RUNNING)]),
        ));

        assert!(model.has(&[Need::AnyOf(&[
            Need::Service(status::Service::Logs),
            Need::Service(status::Service::Metrics)
        ])]));
        assert!(!model.has(&[Need::AnyOf(&[
            Need::Service(status::Service::Logs),
            Need::Service(status::Service::Alerts)
        ])]));
        assert!(model.has(&[Need::AnyOf(&[
            Need::Devices,
            Need::Service(status::Service::Metrics)
        ])]));
        assert!(!model.has(&[Need::AnyOf(&[])]));
    }

    #[test]
    fn a_service_need_is_asked_over_every_stack_of_the_list_not_the_selected_one() {
        let mut model = Model::new(start(vec![stack("a", &[]), stack("b", &[]), sonda_stack()]));
        let seen = |model: &Model| {
            [
                (
                    status::Service::Metrics,
                    Need::Service(status::Service::Metrics),
                ),
                (
                    status::Service::Sonda,
                    Need::Service(status::Service::Sonda),
                ),
            ]
            .map(|(service, need)| (model.reach(service), model.has(&[need])))
        };
        model.apply(Update::Services(
            1,
            defined(&["prometheus"]),
            Ok(vec![row("prometheus", RUNNING)]),
        ));
        model.apply(Update::Services(0, defined(&[]), Ok(Vec::new())));

        let at_a = seen(&model);
        ch(&mut model, 'j');
        let at_b = seen(&model);

        assert_eq!(at_a, [(Reach::NotInLab, true), (Reach::NotInLab, true)]);
        assert_eq!(at_b, [(Reach::Answers, true), (Reach::NotInLab, true)]);
    }

    #[test]
    fn compose_services_are_had_unless_every_watched_stack_has_none() {
        let compose = [Need::ComposeServices];
        let mut model = Model::new(start(vec![stack("a", &[]), stack("b", &[]), sonda_stack()]));
        let before_an_answer = model.has(&compose);

        model.apply(listing(0, Ok(Vec::new())));
        let one_empty = model.has(&compose);
        model.apply(listing(1, Ok(Vec::new())));
        let every_one_empty = model.has(&compose);

        assert_eq!(
            (before_an_answer, one_empty, every_one_empty),
            (true, true, false)
        );
        assert!(!Model::new(start(vec![sonda_stack()])).has(&compose));
    }

    #[test]
    fn an_environment_stack_is_had_when_any_stack_of_the_list_is_an_environment() {
        let environment_need = [Need::EnvironmentStack];

        assert!(Model::new(start(vec![sonda_stack(), stack("a", &[])])).has(&environment_need));
        assert!(!Model::new(start(vec![sonda_stack()])).has(&environment_need));
        assert!(!book_model().has(&environment_need));
    }

    #[test]
    fn an_infrahub_source_is_had_only_in_an_environment_whose_backend_is_infrahub() {
        let environment = [Need::InfrahubSource];

        assert!(devices_model(environment_located("infrahub")).has(&environment));
        assert!(!devices_model(environment_located("file")).has(&environment));
        assert!(!lab_devices_model().has(&environment));
        assert!(!Model::new(start(vec![stack("a", &[])])).has(&environment));
    }

    #[test]
    fn devices_are_had_with_a_source_even_one_that_failed_to_open() {
        let devices = [Need::Devices];
        let failed = Model::new(Start {
            source_error: Some("refused".to_string()),
            ..start(vec![stack("a", &[])])
        });

        assert!(devices_model(environment_located("infrahub")).has(&devices));
        assert!(failed.has(&devices));
        assert!(!Model::new(start(vec![stack("a", &[])])).has(&devices));
    }

    #[test]
    fn lab_nodes_are_had_only_in_a_lab_with_nodes() {
        let lab_nodes = [Need::LabNodes];

        assert!(lab_devices_model().has(&lab_nodes));
        assert!(!devices_model(environment_located("infrahub")).has(&lab_nodes));
    }

    #[test]
    fn nodes_are_had_only_when_they_come_from_one_of_the_kinds() {
        let book = book_model();
        let environment = devices_model(environment_located("infrahub"));

        assert!(book.has(&[Need::Nodes(&[Nodes::Chapters])]));
        assert!(!book.has(&[Need::Nodes(&[Nodes::Project, Nodes::Topology])]));
        assert!(!environment.has(&[Need::Nodes(&[
            Nodes::Chapters,
            Nodes::Project,
            Nodes::Topology
        ])]));
    }

    #[test]
    fn chapters_are_had_only_with_a_book_lab_stack() {
        assert!(book_model().has(&[Need::Chapters]));
        assert!(!devices_model(environment_located("infrahub")).has(&[Need::Chapters]));
    }

    #[test]
    fn every_need_must_be_had() {
        let model = devices_model(environment_located("infrahub"));

        assert!(model.has(&[]));
        assert!(model.has(&[Need::InfrahubSource, Need::Devices]));
        assert!(!model.has(&[Need::InfrahubSource, Need::LabNodes]));
    }

    #[test]
    fn a_stopped_sonda_poller_gives_no_answer() {
        let mut model = sonda_tab();
        let before = model.reach(status::Service::Sonda);

        model.apply(Update::Stopped(
            error_source(status::Service::Sonda).to_string(),
        ));

        assert_eq!(before, Reach::Answers);
        assert_eq!(model.reach(status::Service::Sonda), Reach::NoAnswer);
    }

    #[test]
    fn a_stopped_tail_of_the_container_logs_says_docker_logs_and_leaves_the_logs_service_as_it_was()
    {
        let mut model = Model::new(start(vec![stack("a", &[])]));
        model.apply(every_service_up(0));
        let before = model.reach(status::Service::Logs);

        model.apply(Update::Stopped(DOCKER_LOGS.to_string()));
        let stopped = model
            .error()
            .map(|(source, text, _)| (source.to_string(), text.to_string()));
        model.apply(Update::Logs(
            0,
            "grafana".to_string(),
            Err("gone".to_string()),
        ));

        assert_eq!(before, Reach::Answers);
        assert_eq!(model.reach(status::Service::Logs), Reach::Answers);
        assert_eq!(
            stopped,
            Some(("docker logs".to_string(), "polling stopped".to_string()))
        );
        assert_eq!(model.error().unwrap().0, "docker logs");
    }

    #[test]
    fn a_poller_that_stops_behind_another_error_shows_once_the_errors_before_it_are_gone() {
        let mut model = devices_model(environment_located("infrahub"));
        let at = Instant::now();
        model.tick(at, UNIX_EPOCH, (80, 24));

        model.apply(Update::Alerts(Err("refused".to_string())));
        model.apply(Update::Stopped("metrics".to_string()));
        model.apply(Update::Devices(Err("sot down".to_string())));
        model.apply(Update::Alerts(Err("refused again".to_string())));

        assert_eq!(model.error(), Some(("alerts", "refused again", at)));
        model.apply(Update::Alerts(Ok(Vec::new())));
        assert_eq!(model.error(), Some(("metrics", "polling stopped", at)));
        ch(&mut model, 'x');
        assert_eq!(model.error(), Some(("sot", "sot down", at)));
        ch(&mut model, 'x');
        assert_eq!(model.error(), None);
    }

    fn on_its_row(row: Row) -> Model {
        match row {
            Row::Stack => opened(&["nobs-t-packt"]),
            Row::Service => {
                let mut model = opened(&["nobs-t-packt"]);
                with_services(&mut model, &["grafana", "loki"]);
                model
            }
            Row::Device => devices_model(environment_located("infrahub")),
            Row::Node | Row::EveryNode => {
                let mut model = lab_devices_model();
                model.apply(intended_of(&[(SRL1, Ok(&WANTED)), (SRL2, Ok(&WANTED))]));
                model
            }
            Row::Interface => on_interfaces(lab_devices_model()),
            Row::Chapter | Row::Lab([Nodes::Chapters, ..]) => book_model(),
            Row::Lab([Nodes::Project, ..]) => nodes_model(&fixture("project-two-node")),
            Row::Lab(_) => nodes_model(&fixture("labcli-example")),
        }
    }

    pub(crate) fn nodes_model(dir: &Path) -> Model {
        let located = locate(dir, Some(dir)).unwrap();
        let stacks = stacks(Some(&located), vec![]).unwrap();
        Model::new(Start {
            nodes: located.nodes(),
            topology: Some(located.topology()),
            lab: Some(located),
            home: Workbench::Lab,
            chooser: false,
            ..start(stacks)
        })
    }

    fn scratch_lab(name: &str, files: &[(&str, &str)]) -> Scratch {
        let scratch = Scratch::new(name, "");
        for (from, to) in files {
            let to = scratch.0.join(to);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(fixture(from), to).unwrap();
        }
        scratch
    }

    fn project_with_yaml(name: &str) -> Scratch {
        scratch_lab(
            name,
            &[
                ("project-two-node/nobs_project.yml", "nobs_project.yml"),
                (
                    "labcli-yaml/containerlab/lab.clab.yaml",
                    "containerlab/lab.clab.yaml",
                ),
            ],
        )
    }

    #[test]
    fn the_lab_workbench_exists_in_every_folder_whose_nodes_something_makes_and_nowhere_else() {
        let yaml = project_with_yaml("switcher-yaml");
        let alone = scratch_lab(
            "switcher-alone",
            &[(
                "labcli-example/containerlab/lab.clab.yml",
                "containerlab/lab.clab.yml",
            )],
        );
        let cases = [
            (fixture("book-lab"), Some(Nodes::Chapters)),
            (fixture("project-two-node"), Some(Nodes::Project)),
            (fixture("labcli-example"), Some(Nodes::Topology)),
            (yaml.0.clone(), Some(Nodes::Project)),
            (alone.0.clone(), Some(Nodes::Topology)),
            (fixture("one-service"), None),
            (fixture("env-one"), None),
        ];

        for (dir, nodes) in cases {
            let located = locate(&dir, Some(&dir)).unwrap();
            let own = own_row(&located);
            let model = Model::new(Start {
                nodes: located.nodes(),
                topology: Some(located.topology()),
                lab: Some(located),
                chooser: false,
                ..start(vec![own])
            });
            let mut expected = vec![
                Workbench::Devices,
                Workbench::Services,
                Workbench::Observability,
            ];
            if nodes.is_some() {
                expected.insert(2, Workbench::Lab);
            }

            assert_eq!(
                (model.nodes_from(), model.workbenches()),
                (nodes, expected),
                "{}",
                dir.display()
            );
            assert_eq!(
                workbenches_after(model, "12"),
                [Workbench::Devices, Workbench::Services],
                "{}",
                dir.display()
            );
        }
    }

    #[test]
    fn a_lab_without_chapters_opens_on_its_nodes_and_tab_never_lands_on_a_chapters_box() {
        let mut model = nodes_model(&fixture("project-two-node"));
        let mut seen = vec![model.focus()];
        for _ in 0..3 {
            code(&mut model, KeyCode::Tab);
            seen.push(model.focus());
        }
        ch(&mut model, '2');
        ch(&mut model, '3');
        seen.push(model.focus());

        assert_eq!(
            seen,
            [
                Focus::Tabs,
                Focus::Lines,
                Focus::Tabs,
                Focus::Lines,
                Focus::Tabs
            ]
        );
        assert_eq!(book_model().focus(), Focus::List);
    }

    #[test]
    fn each_lab_key_gives_its_whole_command_in_each_folder_with_nodes() {
        let yaml = project_with_yaml("keys-yaml");
        let (project, topology) = (fixture("project-two-node"), fixture("labcli-example"));
        let deploy: &[&str] = &["project", "deploy", "--yes", "--sudo-no-prompt"];
        let destroy: &[&str] = &["containerlab", "destroy", "--yes", "--sudo-no-prompt"];
        let render: &[&str] = &["project", "render", "--yes"];
        let show: &[&str] = &["containerlab", "inspect", "--sudo-no-prompt"];
        let cases = [
            (&project, 'D', Some(deploy)),
            (&project, 'X', Some(destroy)),
            (&project, 'R', Some(render)),
            (&project, 'S', Some(show)),
            (&yaml.0, 'D', Some(deploy)),
            (&yaml.0, 'X', Some(destroy)),
            (&yaml.0, 'R', Some(render)),
            (&yaml.0, 'S', Some(show)),
            (
                &topology,
                'D',
                Some(&["containerlab", "deploy", "--yes", "--sudo-no-prompt"][..]),
            ),
            (&topology, 'X', Some(destroy)),
            (&topology, 'R', None),
            (&topology, 'S', Some(show)),
        ];

        for (dir, key, words) in cases {
            let mut model = nodes_model(dir);
            let commands = ch(&mut model, key);
            let seen = match (&commands[..], model.question()) {
                ([Command::Run { args, .. }], None) => Some(("runs", args.clone())),
                ([], Some(Question::Pending { args, .. })) => Some(("asks", flat(args))),
                ([], None) => None,
                other => panic!("{key} {other:?}"),
            };
            let expected = words.map(|words| {
                let way = if matches!(key, 'D' | 'X') {
                    "asks"
                } else {
                    "runs"
                };
                let args = [
                    OsString::from("--environment"),
                    dir.clone().into_os_string(),
                ]
                .into_iter()
                .chain(words.iter().map(OsString::from))
                .collect::<Vec<_>>();
                (way, args)
            });

            assert_eq!(seen, expected, "{key} in {}", dir.display());
        }
    }

    #[test]
    fn render_is_neither_in_the_key_line_nor_in_the_help_of_a_lab_without_a_project_file() {
        let topology = nodes_model(&fixture("labcli-example"));
        let project = nodes_model(&fixture("project-two-node"));
        let render = |model: &Model| {
            help_entries(model)
                .into_iter()
                .filter(|(key, _)| key == "R")
                .collect::<Vec<_>>()
        };

        assert_eq!(render(&topology), []);
        assert_eq!(render(&project), [("R".to_string(), "render")]);
        assert!(!key_line(&topology, 200).concat().contains("R render"));
        assert!(key_line(&project, 200).concat().contains("R render"));
    }

    #[test]
    fn a_refused_sudo_of_a_project_or_containerlab_command_steps_aside_with_the_whole_command() {
        let cases = [
            ("project-two-node", 'D', "project deploy"),
            ("project-two-node", 'X', "containerlab destroy"),
            ("project-two-node", 'S', "containerlab inspect"),
            ("labcli-example", 'D', "containerlab deploy"),
        ];
        for (folder, key, command) in cases {
            let mut model = nodes_model(&fixture(folder));
            let mut started = ch(&mut model, key);
            if key != 'S' {
                started = ch(&mut model, 'y');
            }
            assert!(matches!(started[..], [Command::Run { .. }]), "{key}");

            model.apply(Update::ActionError(sudo_refused_line(command)));
            let asked = model.apply(Update::ActionEnded(End::Exited(1)));

            assert_eq!(
                asked,
                [Command::AskSudo(vec![
                    format!("nobs: {command} runs containerlab with sudo;"),
                    "      sudo asks for your password, nobs never sees it".to_string(),
                ])],
                "{key}"
            );
            assert_eq!(model.apply(Update::Asked(Ok(false))), [], "{key}");
            assert_eq!(
                model.run().unwrap().lines,
                [format!(
                    "nobs: {command}: sudo got no password; nothing ran"
                )]
            );
        }
    }

    fn on_another_row(row: Row) -> Model {
        match row {
            Row::Stack | Row::Service => {
                let mut model = book_model();
                ch(&mut model, '2');
                model
            }
            Row::Device => {
                let mut model = book_model();
                model.apply(Update::Devices(Ok(environment_source().devices().unwrap())));
                ch(&mut model, '1');
                model
            }
            Row::Node | Row::EveryNode => devices_model(environment_located("infrahub")),
            Row::Interface => ssh_environment(),
            Row::Chapter | Row::Lab(_) => {
                let lab = environment_located("infrahub");
                let own = own_row(&lab);
                Model::new(Start {
                    lab: Some(lab),
                    home: Workbench::Lab,
                    chooser: false,
                    ..start(vec![own])
                })
            }
        }
    }

    fn ssh_environment() -> Model {
        let mut lab = environment_located("infrahub");
        if let Kind::Environment(environment) = &mut lab.kind {
            environment.devices.reach = nobs_core::environment::Reach::Ssh;
        }
        devices_model(lab)
    }

    const CLAUSES: [(&[&str], &str); 11] = [
        (&["destroy"], "removes the environment's volumes"),
        (
            &["workshop", "reset"],
            "clears silences, maintenance and flap scenarios",
        ),
        (
            &["workshop", "preflight"],
            "flaps srl1, leaves it in maintenance and can take 13 minutes",
        ),
        (&["lab", "deploy"], "takes the other chapters' services down"),
        (
            &["lab", "destroy"],
            "removes the chapter's volumes, every node and the other chapters' services",
        ),
        (
            &["lab", "purge"],
            "takes every scenario down and removes their volumes",
        ),
        (&["lab", "prepare"], "takes every scenario down first"),
        (
            &["lab", "update"],
            "recreates every service of the chapter and its unnamed volumes, and takes the other chapters' services down",
        ),
        (&["lab", "rebuild"], "takes the other chapters' services down"),
        (
            &["project", "deploy"],
            "writes the files under containerlab/ first",
        ),
        (&["containerlab", "destroy"], "removes every node of the lab"),
    ];

    fn agreed_clause(action: &Action) -> Option<&'static str> {
        CLAUSES
            .iter()
            .find(|(words, _)| *words == action.words())
            .map(|(_, clause)| *clause)
    }

    #[test]
    fn a_confirm_action_asks_with_its_whole_command_and_any_other_runs_at_once() {
        for (words, _) in &CLAUSES {
            let named = ACTIONS.iter().any(|action| action.words() == *words);
            assert!(named, "{words:?}");
        }
        for action in &ACTIONS {
            let saying = match action.ask {
                Ask::Saying(saying) => Some(saying),
                Ask::No | Ask::Yes | Ask::Always | Ask::Text | Ask::Push | Ask::Flap => None,
            };
            assert_eq!(saying, agreed_clause(action), "{}", action.key);
            if action.words() == EXEC {
                continue;
            }
            let mut model = on_its_row(action.row);
            let target = model.action_target(action.row).unwrap();
            let args = pieces(action, &target, &model).unwrap();
            let run = Command::Run {
                program: PathBuf::from("/bin/nobs"),
                args: arguments(action, &target, &model).unwrap(),
                login: Login::default(),
                allowed: granted(),
            };
            let commands = ch(&mut model, action.key);
            if action.ask == Ask::Text {
                assert_eq!(commands, [], "{}", action.key);
                assert_eq!(model.question(), None, "{}", action.key);
                assert!(model.entry().is_some(), "{}", action.key);
                continue;
            }
            if !action.entry().confirm && action.ask != Ask::Always {
                let opened = (action.hands_back == HandsBack::Lines)
                    .then_some(Command::OpenTab(Tab::Config));
                let expected: Vec<Command> = [run].into_iter().chain(opened).collect();
                assert_eq!(commands, expected, "{}", action.key);
                assert_eq!(model.question(), None, "{}", action.key);
                continue;
            }
            let clause =
                agreed_clause(action).map_or(String::new(), |clause| format!(", which {clause}"));
            assert_eq!(commands, [], "{}", action.key);
            if action.ask == Ask::Flap {
                assert_eq!(code(&mut model, KeyCode::Enter), [], "{}", action.key);
            }
            let question = model.question().unwrap();
            if !matches!(action.ask, Ask::Push | Ask::Flap) {
                assert!(
                    question.text().ends_with(&format!("{clause}? y/n")),
                    "{}",
                    question.text()
                );
            }
            let place = flat(&args)[1].clone();
            let folder = Path::new(&place).file_name().unwrap().to_string_lossy();
            let rest: Vec<Vec<OsString>> = args[1..]
                .iter()
                .filter(|piece| piece[0] != SAVE)
                .cloned()
                .collect();
            assert_eq!(
                question.command().unwrap().replace(NO_BREAK, " "),
                format!(
                    "nobs --environment {folder} {}",
                    joined(&rest).replace(NO_BREAK, " ")
                )
            );
            assert!(!question
                .command()
                .unwrap()
                .contains(&*place.to_string_lossy()));

            let mut refused = on_its_row(action.row);
            ch(&mut refused, action.key);
            if action.ask == Ask::Flap {
                code(&mut refused, KeyCode::Enter);
            }
            assert_eq!(ch(&mut refused, 'n'), [], "{}", action.key);
            assert!(refused.run().is_none(), "{}", action.key);
            assert_eq!(
                refused.notice(),
                Some(format!("not run: {}", words(&args)).as_str())
            );

            assert_eq!(ch(&mut model, 'y'), [run], "{}", action.key);
        }
    }

    #[test]
    fn down_and_maintenance_ask_first_and_up_runs_at_once() {
        for (key, row, rule, saying) in [
            (
                'd',
                Row::Stack,
                Verdict::Run,
                Some("Stop every service of nobs-t-packt?"),
            ),
            (
                'm',
                Row::Device,
                Verdict::Ask,
                Some("Set maintenance on srl1?"),
            ),
            ('u', Row::Stack, Verdict::Run, None),
        ] {
            let action = ACTIONS
                .iter()
                .find(|action| action.key == key && action.row == row)
                .unwrap();
            let mut model = on_its_row(row);
            assert_eq!(verdict(action, &model), rule, "{key}");
            let target = model.action_target(row).unwrap();
            let args = pieces(action, &target, &model).unwrap();
            let commands = ch(&mut model, key);
            let Some(saying) = saying else {
                assert!(matches!(commands[..], [Command::Run { .. }]), "{key}");
                assert_eq!(model.question(), None, "{key}");
                continue;
            };
            assert_eq!(commands, [], "{key}");
            assert_eq!(model.question().unwrap().text(), format!("{saying} y/n"));
            assert!(model
                .question()
                .unwrap()
                .command()
                .unwrap()
                .ends_with(&joined(&args[1..])));
            assert!(
                matches!(ch(&mut model, 'y')[..], [Command::Run { .. }]),
                "{key}"
            );
        }
    }

    #[test]
    fn an_action_key_on_a_row_of_another_kind_runs_nothing_and_asks_nothing() {
        for action in &ACTIONS {
            let mut model = on_another_row(action.row);
            assert_eq!(ch(&mut model, action.key), [], "{}", action.key);
            assert_eq!(model.question(), None, "{}", action.key);
            assert!(model.run().is_none(), "{}", action.key);
        }
    }

    fn offered(action: &Action, model: &Model) -> bool {
        model
            .action_target(action.row)
            .is_some_and(|target| arguments(action, &target, model).is_some())
    }

    #[test]
    fn every_action_shows_its_hint_once_where_it_is_offered_and_once_in_its_help() {
        for action in &ACTIONS {
            let hint = format!("{} {}", action.key, action.hint);
            let mut model = on_its_row(action.row);
            assert!(offered(action, &model), "{hint}");
            let ready = |model: &Model| {
                model
                    .menu_rows()
                    .iter()
                    .filter(|(row, _)| row.key == action.key && row.hint == action.hint)
                    .filter(|(_, reason)| reason.is_none())
                    .count()
            };
            let line = key_line(&model, 200).concat();
            assert!(line.matches(&hint).count() <= 1, "{hint}: {line}");
            assert_eq!(ready(&model), 1, "{hint}");
            let steps: &[KeyCode] = match action.row {
                Row::Stack | Row::Service => {
                    &[KeyCode::Enter, KeyCode::Char(']'), KeyCode::Char(']')]
                }
                Row::Device => &[
                    KeyCode::Char('j'),
                    KeyCode::Enter,
                    KeyCode::Char(']'),
                    KeyCode::Char(']'),
                    KeyCode::Enter,
                    KeyCode::Esc,
                    KeyCode::Char(']'),
                ],
                Row::Node | Row::EveryNode => &[
                    KeyCode::Char('j'),
                    KeyCode::Enter,
                    KeyCode::Char(']'),
                    KeyCode::Char(']'),
                    KeyCode::Esc,
                ],
                Row::Interface => &[KeyCode::Char(']'), KeyCode::Char('['), KeyCode::Esc],
                Row::Chapter | Row::Lab(_) => &[],
            };
            model.tick(
                Instant::now(),
                UNIX_EPOCH + Duration::from_secs(1_794_232_500),
                (80, 24),
            );
            let mut popup = false;
            for step in steps {
                code(&mut model, *step);
                popup |= model.popup();
                let line = key_line(&model, 200).concat();
                let shown = usize::from(offered(action, &model) && !model.popup());
                assert!(
                    line.matches(&hint).count() <= shown,
                    "{hint} {step:?}: {line}"
                );
                assert_eq!(
                    ready(&model),
                    usize::from(offered(action, &model)),
                    "{hint} {step:?}"
                );
            }
            assert_eq!(popup, action.row == Row::Device, "{hint}");

            let elsewhere = on_another_row(action.row);
            assert!(!offered(action, &elsewhere), "{hint}");
            let line = key_line(&elsewhere, 200).concat();
            assert!(!line.contains(&hint), "{hint}: {line}");
            assert_eq!(ready(&elsewhere), 0, "{hint}");

            let home = on_its_row(action.row);
            assert_eq!(home.workbench(), action.workbench, "{hint}");
            let entries = help_entries(&home);
            let entry = (action.key.to_string(), action.hint);
            assert_eq!(entries.iter().filter(|seen| **seen == entry).count(), 1);
            let key = action.key.to_string();
            let naming = entries
                .iter()
                .filter(|(keys, _)| keys.split_whitespace().any(|seen| seen == key))
                .count();
            assert_eq!(naming, 1, "{hint}: {entries:?}");
        }
    }

    #[test]
    fn an_action_hint_is_absent_from_the_key_line_on_a_row_of_another_kind() {
        for action in &ACTIONS {
            let line = key_line(&on_another_row(action.row), 200).concat();
            assert!(
                !line.split_whitespace().any(|word| word == action.hint),
                "{}: {line}",
                action.hint
            );
        }
    }

    #[test]
    fn a_notice_shows_once_and_the_next_key_clears_it_and_still_acts() {
        let mut model = book_model();
        ch(&mut model, 'X');
        ch(&mut model, 'n');
        assert_eq!(
            model.notice(),
            Some("not run: lab destroy --sudo-no-prompt -s\u{a0}ch1")
        );

        assert_eq!(pick_stack(&mut model, 'j'), [Command::SelectStack(1)]);

        assert_eq!(model.notice(), None);
    }

    #[test]
    fn a_run_that_ended_well_folds_after_a_short_time_and_a_failed_run_stays_open() {
        for (code, folds) in [(0, true), (1, false)] {
            let mut model = opened(&["nobs-t-packt"]);
            running(&mut model);
            model.apply(Update::ActionEnded(End::Exited(code)));
            let ended = model.now();
            let size = (100, 30);

            model.tick(ended + FOLD_AFTER / 2, UNIX_EPOCH, size);
            assert!(model.run_pane());

            model.tick(ended + FOLD_AFTER, UNIX_EPOCH, size);
            assert_eq!(model.run_pane(), !folds, "exit {code}");
        }
    }

    #[test]
    fn a_stopped_action_ends_stopped_and_keeps_the_mark_on_its_row() {
        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);
        let ctrl_c = with(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(handle(&mut model, ctrl_c), [Command::Stop]);
        assert_eq!(state(&model), RunState::Stopping);
        assert!(!model.quit());

        model.apply(Update::ActionEnded(End::Stopped));

        assert_eq!(state(&model), RunState::Ended(End::Stopped));
        assert!(model.failed(&Target::Stack(0)));
        assert!(model.run().unwrap().ended.is_some());
        assert_eq!(handle(&mut model, ctrl_c), [Command::Quit]);
    }

    #[test]
    fn an_action_that_did_not_stop_says_so_on_its_last_line() {
        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);
        model.apply(Update::ActionLine("pulling".to_string()));

        model.apply(Update::ActionEnded(End::NotStopped { group: 4242 }));

        assert_eq!(
            state(&model),
            RunState::Ended(End::NotStopped { group: 4242 })
        );
        assert!(model.failed(&Target::Stack(0)));
        assert_eq!(
            model.run().unwrap().lines,
            [
                "pulling",
                "nobs: the action did not stop: a program it started is still running in process group 4242"
            ]
        );
    }

    #[test]
    fn the_lines_keep_coming_after_the_end_and_only_a_clean_exit_clears_the_mark() {
        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);
        model.apply(Update::ActionEnded(End::Exited(1)));
        assert!(model.failed(&Target::Stack(0)));
        model.apply(Update::ActionLine("late".to_string()));
        assert_eq!(model.run().unwrap().lines, ["late"]);
        assert_eq!(state(&model), RunState::Ended(End::Exited(1)));

        running(&mut model);
        model.apply(Update::ActionEnded(End::Exited(0)));
        assert!(!model.failed(&Target::Stack(0)));
    }

    #[test]
    fn q_while_an_action_runs_asks_and_y_stops_it_and_quits_when_it_ends() {
        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);

        assert_eq!(ch(&mut model, 'q'), []);
        assert_eq!(
            model.question(),
            Some(&Question::Quit {
                sessions: Vec::new(),
                action: true
            })
        );
        assert_eq!(
            model.question().unwrap().text(),
            "an action is running: stop it and quit? y/n"
        );
        assert_eq!(ch(&mut model, 'n'), []);
        assert_eq!(model.notice(), None);
        assert!(!model.quit());

        ch(&mut model, 'q');
        assert_eq!(ch(&mut model, 'y'), [Command::Stop]);
        assert_eq!(state(&model), RunState::Stopping);
        assert!(!model.quit());
        model.apply(Update::ActionEnded(End::Stopped));
        assert!(model.quit());

        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);
        ch(&mut model, 'q');
        model.apply(Update::ActionEnded(End::Exited(0)));
        assert_eq!(ch(&mut model, 'y'), [Command::Quit]);
        assert!(model.quit());
    }

    const SUDO_ACTIONS: [(char, &str); 5] = [
        ('D', "deploy"),
        ('X', "destroy"),
        ('P', "purge"),
        ('R', "prepare"),
        ('S', "show"),
    ];

    fn sudo_started(key: char) -> (Model, Vec<Command>) {
        let mut model = book_model();
        let mut commands = ch(&mut model, key);
        if key != 'S' {
            commands = ch(&mut model, 'y');
        }
        (model, commands)
    }

    fn refuse_sudo(model: &mut Model, word: &str) -> Vec<Command> {
        model.apply(Update::ActionError(
            "sudo: a password is required".to_string(),
        ));
        model.apply(Update::ActionError(sudo_refused_line(&format!(
            "lab {word}"
        ))));
        model.apply(Update::ActionEnded(End::Exited(1)))
    }

    fn ask_sudo(word: &str) -> Command {
        Command::AskSudo(vec![
            format!("nobs: lab {word} runs containerlab with sudo;"),
            "      sudo asks for your password, nobs never sees it".to_string(),
        ])
    }

    #[test]
    fn a_sudo_refusal_of_each_lab_action_asks_once_and_a_good_end_starts_it_once_more() {
        for (key, word) in SUDO_ACTIONS {
            let (mut model, started) = sudo_started(key);
            assert!(matches!(started[..], [Command::Run { .. }]), "{key}");

            assert_eq!(refuse_sudo(&mut model, word), [ask_sudo(word)], "{key}");
            assert_eq!(model.apply(Update::Asked(Ok(true))), started, "{key}");
            let run = model.run().unwrap();
            assert_eq!(
                (run.state, run.asked, run.lines.len()),
                (RunState::Running, true, 0),
                "{key}"
            );
        }
    }

    #[test]
    fn a_sudo_without_a_password_runs_nothing_and_leaves_the_row_unmarked() {
        let (mut model, _) = sudo_started('X');
        refuse_sudo(&mut model, "destroy");

        assert_eq!(model.apply(Update::Asked(Ok(false))), []);

        let run = model.run().unwrap();
        assert_eq!(run.state, RunState::NotRun);
        assert_eq!(
            run.lines,
            ["nobs: lab destroy: sudo got no password; nothing ran"]
        );
        assert!(run.ended.is_some());
        assert!(!model.failed(&Target::Chapter(0)));
        assert_eq!(ch(&mut model, 'X'), []);
        assert!(model.question().is_some());
    }

    #[test]
    fn a_second_refusal_after_the_password_ends_as_today_and_asks_no_more() {
        let (mut model, _) = sudo_started('X');
        refuse_sudo(&mut model, "destroy");
        model.apply(Update::Asked(Ok(true)));

        assert_eq!(refuse_sudo(&mut model, "destroy"), []);

        assert_eq!(state(&model), RunState::Ended(End::Exited(1)));
        assert!(model.failed(&Target::Chapter(0)));
    }

    #[test]
    fn a_refusal_of_a_run_being_stopped_ends_as_today_and_quits_as_asked() {
        let (mut model, _) = sudo_started('X');
        ch(&mut model, 'q');
        assert_eq!(ch(&mut model, 'y'), [Command::Stop]);

        assert_eq!(refuse_sudo(&mut model, "destroy"), []);

        assert_eq!(state(&model), RunState::Ended(End::Exited(1)));
        assert!(model.failed(&Target::Chapter(0)));
        assert!(model.quit());
    }

    #[test]
    fn exit_1_without_the_refusal_of_its_own_command_ends_as_today() {
        for line in [
            "nobs: lab destroy: node containers already exist".to_string(),
            sudo_refused_line("lab deploy"),
        ] {
            let (mut model, _) = sudo_started('X');
            model.apply(Update::ActionError(line.clone()));

            assert_eq!(
                model.apply(Update::ActionEnded(End::Exited(1))),
                [],
                "{line}"
            );

            assert_eq!(state(&model), RunState::Ended(End::Exited(1)), "{line}");
            assert!(model.failed(&Target::Chapter(0)), "{line}");
        }
    }

    #[test]
    fn a_sudo_that_cannot_start_runs_nothing_and_says_why() {
        let (mut model, _) = sudo_started('S');
        refuse_sudo(&mut model, "show");

        let error = "No such file or directory (os error 2)".to_string();
        assert_eq!(model.apply(Update::Asked(Err(error))), []);

        let run = model.run().unwrap();
        assert_eq!(run.state, RunState::NotRun);
        assert_eq!(
            run.lines,
            ["nobs: lab show: cannot run sudo: No such file or directory (os error 2); nothing ran"]
        );
        assert!(!model.failed(&Target::Chapter(0)));
    }

    #[test]
    fn a_refusal_leaves_the_typed_session_open_with_its_lines_and_closes_none() {
        let mut model = lab_devices_model();
        ch(&mut model, '3');
        ch(&mut model, 'P');
        ch(&mut model, 'y');
        ch(&mut model, '1');
        let id = opened_id(&ch(&mut model, 't')).unwrap();
        model.apply(Update::TermOutput(id, b"kept line".to_vec()));
        assert_eq!(state_of(&model, SRL1), Some(State::Typing));

        assert_eq!(refuse_sudo(&mut model, "purge"), [ask_sudo("purge")]);

        assert_eq!(state_of(&model, SRL1), Some(State::Connected { up: 0 }));
        assert!(model.sessions.typed().is_none());
        let session = model.sessions.of(SRL1).unwrap();
        assert!(session.screen.screen().contents().contains("kept line"));
    }

    #[test]
    fn j_and_k_move_between_the_chapters_of_the_lab_workbench() {
        let mut model = book_model();
        assert_eq!(model.workbench(), Workbench::Lab);
        assert_eq!(model.chapters(), [0, 1]);
        assert_eq!(model.selected_chapter(), Some(0));

        assert_eq!(ch(&mut model, 'j'), []);
        assert_eq!(model.selected_chapter(), Some(1));
        ch(&mut model, 'j');
        assert_eq!(model.selected_chapter(), Some(1));
        code(&mut model, KeyCode::Up);
        assert_eq!(model.selected_chapter(), Some(0));

        ch(&mut model, 'j');
        ch(&mut model, 'D');
        assert_eq!(model.question().unwrap().text(), DEPLOY_CH2);
        assert!(model
            .question()
            .unwrap()
            .command()
            .unwrap()
            .ends_with(&format!("-s{NO_BREAK}ch2")));
        assert_eq!(opened(&["a"]).selected_chapter(), None);
    }

    fn nodes(names: &[&str]) -> Update {
        Update::Nodes(Ok(names
            .iter()
            .map(|name| book::NodeRow {
                name: name.to_string(),
                kind: "nokia_srlinux".to_string(),
                state: Some("running".to_string()),
            })
            .collect()))
    }

    #[test]
    fn tab_moves_the_lab_focus_and_j_k_move_only_the_pane_with_the_focus() {
        let mut model = book_model();
        model.apply(nodes(&["a", "b", "c"]));
        assert_eq!(model.focus(), Focus::List);

        ch(&mut model, 'j');
        assert_eq!((model.selected_chapter(), model.node_row()), (Some(1), 0));

        code(&mut model, KeyCode::Tab);
        assert_eq!(model.focus(), Focus::Tabs);
        ch(&mut model, 'j');
        assert_eq!((model.selected_chapter(), model.node_row()), (Some(1), 1));

        code(&mut model, KeyCode::Tab);
        assert_eq!(model.focus(), Focus::Lines);
        code(&mut model, KeyCode::Tab);
        assert_eq!(model.focus(), Focus::List);
        ch(&mut model, 'k');
        assert_eq!((model.selected_chapter(), model.node_row()), (Some(0), 1));

        code(&mut model, KeyCode::Tab);
        code(&mut model, KeyCode::Esc);
        assert_eq!(model.focus(), Focus::List);

        ch(&mut model, '2');
        code(&mut model, KeyCode::Enter);
        assert_eq!(model.focus(), Focus::Tabs);
        ch(&mut model, '3');
        assert_eq!(
            (model.workbench(), model.focus()),
            (Workbench::Lab, Focus::List)
        );
    }

    fn tabbed(model: &mut Model) -> Focus {
        code(model, KeyCode::Tab);
        model.focus()
    }

    #[test]
    fn tab_goes_from_the_chapters_to_the_nodes_to_the_overview_and_back() {
        let mut model = book_model();
        assert_eq!(model.focus(), Focus::List);

        let stops = [tabbed(&mut model), tabbed(&mut model), tabbed(&mut model)];

        assert_eq!(stops, [Focus::Tabs, Focus::Lines, Focus::List]);
    }

    #[test]
    fn enter_goes_from_the_stacks_to_the_scenarios_to_the_details_and_esc_goes_back() {
        let mut model = sonda_tab();
        code(&mut model, KeyCode::Esc);
        assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Sonda));

        let stops = [KeyCode::Enter, KeyCode::Enter, KeyCode::Esc, KeyCode::Esc].map(|key| {
            code(&mut model, key);
            model.focus()
        });

        assert_eq!(stops, [Focus::Tabs, Focus::Lines, Focus::Tabs, Focus::List]);
    }

    const IN_KEYS: [KeyCode; 3] = [KeyCode::Right, KeyCode::Char('l'), KeyCode::Enter];
    const OUT_KEYS: [KeyCode; 3] = [KeyCode::Left, KeyCode::Char('h'), KeyCode::Esc];

    fn web_stack() -> Model {
        let mut model = opened(&["a"]);
        model.apply(listing(0, Ok(vec![row("web", "running")])));
        model
    }

    fn on_alert_timeline() -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(srl1_alerts(1));
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        model
    }

    #[test]
    fn right_l_and_enter_go_into_the_selected_thing_on_every_workbench_and_the_chooser() {
        for inward in IN_KEYS {
            let mut model = chooser(&["a", "b"]);
            assert_eq!(code(&mut model, inward), [], "{inward:?}");
            assert_eq!(model.take_pick(), Some(0), "{inward:?}");

            let mut model = web_stack();
            code(&mut model, inward);
            assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Overview));
            code(&mut model, inward);
            assert_eq!(model.tab(), Tab::Logs, "{inward:?}");
            assert!(model.logs_open(), "{inward:?}");

            let mut model = sonda_tab();
            assert_eq!(model.focus(), Focus::Tabs);
            code(&mut model, inward);
            assert_eq!(model.focus(), Focus::Lines, "{inward:?}");
            assert_eq!(model.sonda().prompt(), &Prompt::None, "{inward:?}");

            let mut model = devices_model(environment_located("infrahub"));
            code(&mut model, inward);
            assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Overview));

            let mut model = on_alert_timeline();
            code(&mut model, inward);
            assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Timeline));
            code(&mut model, inward);
            assert!(model.popup_entry().is_some(), "{inward:?}");

            let mut model = book_model();
            let stops = [inward, inward, inward].map(|key| {
                code(&mut model, key);
                model.focus()
            });
            assert_eq!(stops, [Focus::Tabs, Focus::Tabs, Focus::Tabs], "{inward:?}");

            let mut model = observability_model(three_alerts());
            code(&mut model, inward);
            assert_eq!(
                (model.workbench(), model.tab()),
                (Workbench::Devices, Tab::Timeline),
                "{inward:?}"
            );
        }
    }

    #[test]
    fn left_h_and_esc_go_back_out_on_every_workbench_and_close_the_popup_the_pane_and_the_help() {
        for outward in OUT_KEYS {
            let mut model = web_stack();
            code(&mut model, KeyCode::Enter);
            code(&mut model, KeyCode::Enter);
            assert_eq!(code(&mut model, outward), [], "{outward:?}");
            assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Overview));
            code(&mut model, KeyCode::Enter);
            code(&mut model, outward);
            assert_eq!(model.focus(), Focus::List, "{outward:?}");

            let mut model = sonda_tab();
            code(&mut model, KeyCode::Enter);
            code(&mut model, outward);
            assert_eq!(model.focus(), Focus::Tabs, "{outward:?}");
            code(&mut model, outward);
            assert_eq!(model.focus(), Focus::List, "{outward:?}");

            let mut model = devices_model(environment_located("infrahub"));
            code(&mut model, KeyCode::Enter);
            code(&mut model, outward);
            assert_eq!(model.focus(), Focus::List, "{outward:?}");

            let mut model = on_alert_timeline();
            code(&mut model, KeyCode::Enter);
            code(&mut model, KeyCode::Enter);
            code(&mut model, outward);
            assert!(model.popup_entry().is_none(), "{outward:?}");
            assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Timeline));

            let mut model = web_stack();
            ch(&mut model, 'o');
            code(&mut model, outward);
            assert!(!model.run_pane(), "{outward:?}");

            let mut model = book_model();
            code(&mut model, KeyCode::Tab);
            code(&mut model, KeyCode::Tab);
            let stops = [outward, outward, outward].map(|key| {
                code(&mut model, key);
                model.focus()
            });
            assert_eq!(
                stops,
                [Focus::Tabs, Focus::List, Focus::List],
                "{outward:?}"
            );

            let mut model = web_stack();
            ch(&mut model, '?');
            code(&mut model, outward);
            assert!(!model.help(), "{outward:?}");
        }
    }

    #[test]
    fn beside_the_run_pane_the_first_key_out_closes_the_entry_and_the_second_folds_the_pane() {
        for outward in OUT_KEYS {
            let mut model = on_alert_timeline();
            code(&mut model, KeyCode::Enter);
            model.run_pane = true;
            code(&mut model, KeyCode::Enter);
            assert!(model.popup(), "{outward:?}");
            let line = key_line(&model, 60).concat();
            assert!(line.contains("Esc close"), "{line}");

            code(&mut model, outward);
            assert_eq!((model.popup(), model.run_pane()), (false, true));
            let line = key_line(&model, 60).concat();
            assert!(line.contains("Esc fold"), "{line}");

            code(&mut model, outward);
            assert!(!model.run_pane(), "{outward:?}");
            assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Timeline));
        }
    }

    #[test]
    fn tab_and_shift_tab_change_the_detail_tab_on_devices_services_and_observability() {
        let mut model = devices_model(environment_located("infrahub"));
        let tabs = model.device_tabs();
        code(&mut model, KeyCode::Tab);
        assert_eq!((model.focus(), model.tab()), (Focus::List, tabs[1]));
        code(&mut model, KeyCode::BackTab);
        assert_eq!((model.focus(), model.tab()), (Focus::List, tabs[0]));
        code(&mut model, KeyCode::Enter);
        code(&mut model, KeyCode::Tab);
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, tabs[1]));
        code(&mut model, KeyCode::BackTab);
        code(&mut model, KeyCode::BackTab);
        assert_eq!(model.tab(), tabs[tabs.len() - 1]);

        let mut model = web_stack();
        code(&mut model, KeyCode::Enter);
        code(&mut model, KeyCode::Tab);
        assert_eq!(model.tab(), Tab::Logs);
        assert!(model.logs_open());
        code(&mut model, KeyCode::Tab);
        assert_eq!(model.tab(), Tab::Overview);
        code(&mut model, KeyCode::BackTab);
        code(&mut model, KeyCode::BackTab);
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Overview));

        let mut model = web_stack();
        code(&mut model, KeyCode::Tab);
        assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Logs));
        code(&mut model, KeyCode::BackTab);
        assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Overview));
        code(&mut model, KeyCode::BackTab);
        assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Logs));

        let mut model = observability_model(three_alerts());
        code(&mut model, KeyCode::Tab);
        assert_eq!(model.tab(), Tab::Logs);
        code(&mut model, KeyCode::BackTab);
        code(&mut model, KeyCode::BackTab);
        assert_eq!(model.tab(), Tab::Metrics);
    }

    #[test]
    fn enter_on_a_device_row_opens_the_tab_that_is_shown() {
        let environment: fn() -> Model = || devices_model(environment_located("infrahub"));
        for build in [environment, lab_devices_model] {
            for (turns, tab) in build().device_tabs().iter().enumerate() {
                let mut model = build();
                for _ in 0..turns {
                    code(&mut model, KeyCode::Tab);
                }
                assert_eq!(model.tab(), *tab);

                code(&mut model, KeyCode::Enter);

                assert_eq!((model.focus(), model.tab()), (Focus::Tabs, *tab));
            }
        }

        let mut model = on_alert_timeline();
        code(&mut model, KeyCode::Tab);
        assert_eq!(model.tab(), Tab::Interfaces);
        code(&mut model, KeyCode::Enter);
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Timeline));
    }

    #[test]
    fn tab_in_the_run_pane_says_to_fold_it_first_where_there_are_tabs() {
        let on = |mut model: Model, keys: &str| {
            typed(&mut model, keys);
            assert_eq!(model.focus(), Focus::Run);
            model
        };
        let devices = || devices_model(environment_located("infrahub"));
        for pressed in [KeyCode::Tab, KeyCode::BackTab] {
            for keys in ["o", "2o", "3o"] {
                let mut model = on(devices(), keys);
                let shown = model.tab();

                assert_eq!(code(&mut model, pressed), []);

                let text = "Esc folds the run pane; then Tab changes the tab";
                assert_eq!(model.notice(), Some(text), "{keys} {pressed:?}");
                assert_eq!((model.focus(), model.tab()), (Focus::Run, shown));
                code(&mut model, KeyCode::Esc);
                code(&mut model, pressed);
                assert_eq!(model.notice(), None, "{keys} {pressed:?}");
                assert_ne!(model.tab(), shown, "{keys} {pressed:?}");
            }

            let mut tabless = opened(&["nobs-t-packt"]);
            tabless.apply(listing(0, Ok(Vec::new())));
            let mut tabless = on(tabless, "o");
            code(&mut tabless, pressed);
            assert_eq!(tabless.notice(), Some("no tabs here"), "{pressed:?}");

            let mut lab = on(book_model(), "o");
            let text = keymap::idle_text(&lab, pressed);
            assert_eq!(text.as_deref(), Some("no tabs here"), "{pressed:?}");
            code(&mut lab, pressed);
            assert_eq!(lab.notice(), None, "{pressed:?}");
            assert_ne!(lab.focus(), Focus::Run, "{pressed:?}");

            let mut helped = on(devices(), "o");
            ch(&mut helped, '?');
            code(&mut helped, pressed);
            let text = "Tab and Shift-Tab change the tab where there are tabs";
            assert_eq!(helped.notice(), Some(text), "{pressed:?}");
        }
    }

    #[test]
    fn x_in_the_chooser_closes_the_error_line_and_leaves_the_chooser_open() {
        let mut model = lab_devices_model();
        ch(&mut model, 'e');
        model.fail("a source", "refused".to_string());

        assert_eq!(ch(&mut model, 'x'), []);
        assert_eq!((model.error(), model.notice()), (None, None));
        assert!(model.chooser());

        assert_eq!(ch(&mut model, 'x'), []);
        let text = "x closes the red error line when one shows";
        assert_eq!(model.notice(), Some(text));
        assert!(model.chooser());
    }

    #[test]
    fn tab_and_shift_tab_cycle_the_lab_panes_both_ways() {
        let mut model = book_model();
        let forward = [tabbed(&mut model), tabbed(&mut model), tabbed(&mut model)];
        let back = [KeyCode::BackTab; 3].map(|key| {
            code(&mut model, key);
            model.focus()
        });

        assert_eq!(forward, [Focus::Tabs, Focus::Lines, Focus::List]);
        assert_eq!(back, [Focus::Lines, Focus::Tabs, Focus::List]);
    }

    #[test]
    fn o_opens_and_focuses_the_run_pane_focuses_an_open_one_and_folds_a_focused_one() {
        let mut model = web_stack();
        ch(&mut model, 'o');
        assert_eq!((model.run_pane(), model.focus()), (true, Focus::Run));
        model.set_run_view(None);
        assert_eq!((model.run_pane(), model.focus()), (true, Focus::List));
        ch(&mut model, 'o');
        assert_eq!((model.run_pane(), model.focus()), (true, Focus::Run));
        ch(&mut model, 'o');
        assert_eq!((model.run_pane(), model.focus()), (false, Focus::List));
    }

    #[test]
    fn up_and_down_scroll_the_help_as_j_and_k_do() {
        let mut model = web_stack();
        ch(&mut model, '?');
        ch(&mut model, '?');
        model.set_help_overflow(3);
        code(&mut model, KeyCode::Down);
        code(&mut model, KeyCode::Down);
        assert_eq!(model.help_scroll(), 2);
        code(&mut model, KeyCode::Up);
        assert_eq!(model.help_scroll(), 1);
    }

    #[test]
    fn on_the_sonda_tab_n_asks_for_a_scenario_to_load_and_l_goes_into_the_details() {
        let mut model = sonda_tab();
        ch(&mut model, 'n');
        assert_eq!(model.sonda().prompt(), &Prompt::Path(String::new()));

        let mut model = sonda_tab();
        ch(&mut model, 'l');
        assert_eq!(model.sonda().prompt(), &Prompt::None);
        assert_eq!(model.focus(), Focus::Lines);
    }

    #[test]
    fn j_and_k_on_a_pane_of_lines_move_no_row_and_keys_elsewhere_move_no_pane() {
        let mut model = book_model();
        model.apply(nodes(&["a", "b", "c"]));
        ch(&mut model, 'j');
        tabbed(&mut model);
        tabbed(&mut model);
        model.set_lab_overflow(3);

        ch(&mut model, 'j');
        code(&mut model, KeyCode::Down);
        ch(&mut model, 'k');
        assert_eq!(
            (
                model.selected_chapter(),
                model.node_row(),
                model.lab_scroll()
            ),
            (Some(1), 0, 1)
        );

        tabbed(&mut model);
        ch(&mut model, 'j');
        assert_eq!((model.selected_chapter(), model.lab_scroll()), (Some(1), 1));
        tabbed(&mut model);
        ch(&mut model, 'j');
        code(&mut model, KeyCode::Down);
        ch(&mut model, 'k');
        assert_eq!((model.node_row(), model.lab_scroll()), (1, 1));

        let mut model = sonda_tab();
        sonda_rows(&mut model);
        code(&mut model, KeyCode::Enter);
        assert_eq!(model.focus(), Focus::Lines);
        assert_eq!(ch(&mut model, 'j'), []);
        assert_eq!(code(&mut model, KeyCode::Down), []);
        assert_eq!(model.sonda().selected().unwrap().id, "a1");
    }

    #[test]
    fn the_action_keys_act_with_the_focus_on_a_pane_of_lines() {
        let mut model = book_model();
        ch(&mut model, 'j');
        tabbed(&mut model);
        tabbed(&mut model);
        ch(&mut model, 'D');
        assert_eq!(model.question().unwrap().text(), DEPLOY_CH2);
        assert!(model
            .question()
            .unwrap()
            .command()
            .unwrap()
            .ends_with(&format!("-s{NO_BREAK}ch2")));

        let mut model = sonda_tab();
        sonda_rows(&mut model);
        code(&mut model, KeyCode::Enter);
        assert_eq!(model.focus(), Focus::Lines);
        assert_eq!(
            ch(&mut model, 'r'),
            [Command::Sonda(data::Command::Refresh)]
        );
        ch(&mut model, 'n');
        ch(&mut model, 'j');
        assert_eq!(model.sonda().prompt(), &Prompt::Path("j".to_string()));
        code(&mut model, KeyCode::Esc);
        ch(&mut model, 'd');
        assert_eq!(model.sonda().prompt(), &Prompt::Delete("a1".to_string()));
        assert_eq!(
            ch(&mut model, 'y'),
            [Command::Sonda(data::Command::Delete(
                "a1".to_string(),
                granted()
            ))]
        );
        assert_eq!(model.focus(), Focus::Lines);
    }

    #[test]
    fn a_new_chapter_or_scenario_puts_the_pane_at_its_first_line_and_a_shorter_text_keeps_it_inside(
    ) {
        let mut model = book_model();
        tabbed(&mut model);
        tabbed(&mut model);
        model.set_lab_overflow(3);
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        assert_eq!(model.lab_scroll(), 2);

        model.set_lab_overflow(1);
        assert_eq!(model.lab_scroll(), 1);

        code(&mut model, KeyCode::Tab);
        ch(&mut model, 'j');
        assert_eq!((model.selected_chapter(), model.lab_scroll()), (Some(1), 0));
    }

    #[test]
    fn tab_keeps_two_stops_where_no_pane_of_lines_stands_and_a_new_view_takes_the_focus_off_a_missing_pane(
    ) {
        let mut devices = devices_model(environment_located("infrahub"));
        let mut overview = opened(&["a"]);
        with_services(&mut overview, &["grafana"]);
        let mut logs = opened(&["a"]);
        with_services(&mut logs, &["grafana"]);
        ch(&mut logs, 'l');
        ch(&mut logs, 'l');
        assert_eq!((logs.focus(), logs.tab()), (Focus::Tabs, Tab::Logs));
        code(&mut logs, KeyCode::Esc);
        assert_eq!(logs.focus(), Focus::List);
        for model in [&mut devices, &mut overview] {
            assert_eq!(model.focus(), Focus::List);
            let stops = [KeyCode::Enter, KeyCode::Esc].map(|key| {
                code(model, key);
                model.focus()
            });
            assert_eq!(stops, [Focus::Tabs, Focus::List]);
        }

        let mut model = sonda_tab();
        code(&mut model, KeyCode::Enter);
        ch(&mut model, ']');
        assert_eq!((model.tab(), model.focus()), (Tab::Overview, Focus::Tabs));

        for (key, workbench) in [('1', Workbench::Devices), ('2', Workbench::Services)] {
            let mut model = book_model();
            tabbed(&mut model);
            tabbed(&mut model);
            ch(&mut model, key);
            assert_eq!((model.workbench(), model.focus()), (workbench, Focus::Tabs));
        }

        let mut model = book_model();
        ch(&mut model, '2');
        let simulator = vec![row("sonda-server", "running")];
        model.apply(listing(model.selected_stack(), Ok(simulator)));
        code(&mut model, KeyCode::Enter);
        ch(&mut model, '[');
        assert_eq!(model.tab(), Tab::Sonda);
        ch(&mut model, '3');
        tabbed(&mut model);
        tabbed(&mut model);
        ch(&mut model, '2');
        assert_eq!(
            (model.workbench(), model.tab(), model.focus()),
            (Workbench::Services, Tab::Sonda, Focus::Lines)
        );
    }

    const DEPLOY_CH2: &str =
        "Deploy chapter ch2, which takes the other chapters' services down? y/n";

    #[test]
    fn an_action_asks_about_the_selected_chapter_in_both_focuses() {
        let mut listed = book_model();
        ch(&mut listed, 'j');
        ch(&mut listed, 'D');
        let question = listed.question().unwrap().text();
        assert_eq!(question, DEPLOY_CH2);
        assert!(listed
            .question()
            .unwrap()
            .command()
            .unwrap()
            .ends_with(&format!("-s{NO_BREAK}ch2")));
        let lab = book_dir();
        let deploy = nobs(&[
            "--environment",
            &lab,
            "lab",
            "deploy",
            "--yes",
            "--sudo-no-prompt",
            "-s",
            "ch2",
        ]);
        assert_eq!(ch(&mut listed, 'y'), std::slice::from_ref(&deploy));

        let mut model = book_model();
        model.apply(nodes(&["a", "b", "c"]));
        ch(&mut model, 'j');
        code(&mut model, KeyCode::Tab);
        ch(&mut model, 'D');
        assert_eq!(model.question().unwrap().text(), question);
        ch(&mut model, 'n');
        assert_eq!(model.question(), None);
        ch(&mut model, 'D');
        assert_eq!(model.question().unwrap().text(), question);
        assert_eq!(ch(&mut model, 'y'), [deploy]);

        ch(&mut model, '?');
        ch(&mut model, '?');
        model.set_help_overflow(5);
        ch(&mut model, 'j');
        assert_eq!((model.help_scroll(), model.node_row()), (1, 0));
        code(&mut model, KeyCode::Esc);

        let running = format!(
            "one action at a time: {} is running",
            model.run().unwrap().words
        );
        assert_eq!(model.focus(), Focus::Tabs);
        assert_eq!(ch(&mut model, 'D'), []);
        assert_eq!(model.notice(), Some(running.as_str()));
        code(&mut model, KeyCode::Tab);
        code(&mut model, KeyCode::Tab);
        assert_eq!(model.focus(), Focus::List);
        assert_eq!(ch(&mut model, 'D'), []);
        assert_eq!(model.notice(), Some(running.as_str()));
        assert_eq!(model.question(), None);
    }

    #[test]
    fn a_cursor_stays_on_a_row_that_exists() {
        let mut model = book_model();
        model.apply(nodes(&["b", "a"]));
        let names: Vec<&str> = model.nodes().iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);

        model.apply(nodes(&["a", "b", "c"]));
        code(&mut model, KeyCode::Tab);
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        assert_eq!(model.node_row(), 2);
        model.apply(nodes(&["a"]));
        assert_eq!(model.node_row(), 0);
        model.apply(nodes(&[]));
        assert_eq!(model.node_row(), 0);

        let mut model = devices_model(environment_located("infrahub"));
        let mut list = model.devices().to_vec();
        let first = list[0].interfaces[0].clone();
        let named = |count: usize| {
            (1..=count)
                .map(|index| {
                    let mut interface = first.clone();
                    interface.name = format!("e{index}");
                    interface
                })
                .collect::<Vec<_>>()
        };
        list[0].interfaces = named(5);
        list[1].interfaces = named(5);
        model.apply(Update::Devices(Ok(list.clone())));
        code(&mut model, KeyCode::Enter);
        ch(&mut model, ']');
        assert_eq!(model.tab(), Tab::Interfaces);
        for _ in 0..4 {
            ch(&mut model, 'j');
        }
        assert_eq!(model.interface_row(), 4);
        list[0].interfaces = named(2);
        model.apply(Update::Devices(Ok(list)));
        assert_eq!(model.interface_row(), 1);
        code(&mut model, KeyCode::Esc);
        ch(&mut model, 'j');
        assert_eq!(model.selected_device().unwrap().name, "srl2");
        assert_eq!(model.interface_row(), 0);

        let mut model = devices_model(environment_located("infrahub"));
        model.apply(srl1_alerts(3));
        code(&mut model, KeyCode::Enter);
        ch(&mut model, ']');
        ch(&mut model, ']');
        assert_eq!(model.tab(), Tab::Timeline);
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        assert_eq!(model.timeline_row(), 2);
        model.apply(srl1_alerts(1));
        assert_eq!(model.timeline().len(), 1);
        assert_eq!(model.timeline_row(), 0);
    }

    fn srl1_alerts(count: usize) -> Update {
        Update::Alerts(Ok((0..count)
            .map(|index| {
                alert(
                    "srl1",
                    &format!("a{index}"),
                    &format!("2026-11-09T13:5{index}:00Z"),
                )
            })
            .collect()))
    }

    #[test]
    fn k_in_the_timeline_moves_from_the_row_shown_after_entries_leave() {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(srl1_alerts(4));
        code(&mut model, KeyCode::Enter);
        ch(&mut model, ']');
        ch(&mut model, ']');
        for _ in 0..3 {
            ch(&mut model, 'j');
        }
        assert_eq!(model.timeline_row(), 3);
        model.apply(srl1_alerts(2));
        assert_eq!(model.timeline_row(), 1);

        ch(&mut model, 'k');

        assert_eq!(model.timeline_row(), 0);
    }

    #[test]
    fn a_typed_filter_moves_the_cursor_only_off_a_hidden_row_and_starts_what_j_starts() {
        let devices = || devices_model(environment_located("infrahub"));
        let mut twin = devices();
        let by_j = ch(&mut twin, 'j');
        assert_eq!(by_j, [Command::SelectDevice("srl2".to_string())]);
        let mut model = devices();
        ch(&mut model, '/');
        assert_eq!(ch(&mut model, '2'), by_j);
        code(&mut model, KeyCode::Enter);
        assert_eq!(
            (snapshot(&model), model.cursor(), model.device),
            (snapshot(&twin), twin.cursor(), twin.device)
        );
        ch(&mut model, '/');
        assert_eq!(code(&mut model, KeyCode::Esc), []);
        ch(&mut model, '/');
        assert_eq!(ch(&mut model, 'z'), []);
        assert_eq!(ch(&mut model, 'z'), []);
        assert!(model.visible_devices().is_empty());
        assert_eq!(model.cursor(), Cursor::Device(1));

        let mut model = devices();
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        assert_eq!(model.cursor(), Cursor::Alert(0));
        ch(&mut model, '/');
        assert_eq!(ch(&mut model, '1'), []);
        assert_eq!(model.cursor(), Cursor::Alert(0));
    }

    #[test]
    fn a_new_device_list_that_hides_the_cursor_row_under_a_kept_filter_moves_it_and_tells_the_pollers(
    ) {
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, 'j');
        ch(&mut model, '/');
        typed(&mut model, "srl2");
        code(&mut model, KeyCode::Enter);
        assert_eq!(model.cursor(), Cursor::Device(1));
        let mut list = model.devices().to_vec();
        let mut srl0 = list[0].clone();
        srl0.name = "srl0".to_string();
        list.insert(0, srl0);

        let commands = model.apply(Update::Devices(Ok(list)));

        assert_eq!(commands, [Command::SelectDevice("srl2".to_string())]);
        assert_eq!(model.cursor(), Cursor::Device(2));
        assert_eq!(model.selected_device().unwrap().name, "srl2");
    }

    #[test]
    fn the_last_alert_leaving_under_a_kept_filter_moves_the_cursor_where_k_moves_it() {
        let on_first_alert = || {
            let mut model = devices_model(environment_located("infrahub"));
            ch(&mut model, 'j');
            ch(&mut model, 'j');
            assert_eq!(model.cursor(), Cursor::Alert(0));
            ch(&mut model, '/');
            ch(&mut model, '1');
            code(&mut model, KeyCode::Enter);
            model
        };
        let mut twin = on_first_alert();
        let by_k = ch(&mut twin, 'k');
        let mut model = on_first_alert();

        let commands = model.apply(Update::Alerts(Ok(Vec::new())));

        assert_eq!(commands, [Command::SelectDevice("srl1".to_string())]);
        assert_eq!(commands, by_k);
        assert_eq!(model.cursor(), Cursor::Device(0));
        assert_eq!(model.cursor(), twin.cursor());
        assert_eq!(model.selected_device().unwrap().name, "srl1");
    }

    #[test]
    fn the_last_alert_leaving_while_the_filter_shows_no_device_puts_the_cursor_on_a_shown_row_when_it_widens(
    ) {
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        assert_eq!(model.cursor(), Cursor::Alert(0));
        ch(&mut model, '/');
        ch(&mut model, 'z');
        assert!(model.visible_devices().is_empty());

        model.apply(Update::Alerts(Ok(Vec::new())));
        code(&mut model, KeyCode::Backspace);

        let Cursor::Device(at) = model.cursor() else {
            panic!("cursor not on a device: {:?}", model.cursor());
        };
        assert!(model.visible_devices().contains(&at));
    }

    fn acts(model: &mut Model, pressed: KeyCode) -> bool {
        let state = |model: &Model| {
            format!(
                "{} {} {} {:?}",
                snapshot(model),
                model.question().is_some(),
                model.login_entry().is_some(),
                model.cursor()
            )
        };
        let before = state(model);
        let commands = code(model, pressed);
        !commands.is_empty() || state(model) != before
    }

    fn hidden_by_zz(mut model: Model) -> Model {
        ch(&mut model, '/');
        typed(&mut model, "zz");
        code(&mut model, KeyCode::Enter);
        model
    }

    #[test]
    fn with_no_alert_answer_the_cursor_leaves_the_alert_rows_and_j_cannot_reach_them() {
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        assert_eq!(model.cursor(), Cursor::Alert(0));

        model.apply(Update::Alerts(Err("refused".to_string())));
        assert!(matches!(model.cursor(), Cursor::Device(_)));
        for _ in 0..3 {
            ch(&mut model, 'j');
        }

        assert!(
            matches!(model.cursor(), Cursor::Device(_)),
            "{:?}",
            model.cursor()
        );
    }

    fn on_second_alert() -> Model {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(srl1_alerts(2));
        for _ in 0..3 {
            ch(&mut model, 'j');
        }
        assert_eq!(model.cursor(), Cursor::Alert(1));
        model
    }

    #[test]
    fn after_the_alert_rows_stop_being_drawn_j_and_k_step_onto_a_drawn_row() {
        let names: Vec<&str> = SERVICES.iter().map(|row| row.compose).collect();
        let gone = || {
            [
                Update::Stopped("alerts".to_string()),
                Update::Services(0, defined(&names), Ok(Vec::new())),
            ]
        };
        for pressed in ['j', 'k'] {
            for (case, update) in gone().into_iter().enumerate() {
                let mut model = on_second_alert();
                model.apply(update);
                assert!(model.shown_alerts().is_empty());
                assert!(model.devices_can_step());

                ch(&mut model, pressed);

                assert_eq!(
                    model.drawn_cursor(),
                    Some(model.cursor()),
                    "{pressed} {case}"
                );
            }
        }
    }

    #[test]
    fn after_the_alert_rows_stop_being_drawn_under_a_filter_hiding_the_selected_device_j_steps_onto_a_shown_device(
    ) {
        let mut model = on_second_alert();
        assert_eq!(model.selected_device().unwrap().name, "srl2");
        ch(&mut model, '/');
        ch(&mut model, '1');
        code(&mut model, KeyCode::Enter);
        model.apply(Update::Stopped("alerts".to_string()));
        assert!(model.devices_can_step());

        let commands = ch(&mut model, 'j');

        assert_eq!(commands, [Command::SelectDevice("srl1".to_string())]);
        assert_eq!(model.cursor(), Cursor::Device(0));
    }

    #[test]
    fn with_the_filter_hiding_every_device_enter_opens_nothing() {
        let mut model = hidden_by_zz(devices_model(environment_located("infrahub")));
        assert!(model.visible_devices().is_empty());

        assert_eq!(code(&mut model, KeyCode::Enter), []);

        assert_eq!(model.focus(), Focus::List);
    }

    #[test]
    fn with_the_cursor_on_nothing_the_row_keys_and_the_row_actions_do_nothing() {
        let devices = || devices_model(environment_located("infrahub"));
        let cases: [(fn() -> Model, KeyCode); 4] = [
            (devices, KeyCode::Enter),
            (devices, KeyCode::Char('m')),
            (lab_devices_model, KeyCode::Char('t')),
            (lab_devices_model, KeyCode::Char('g')),
        ];
        for (build, pressed) in cases {
            let mut shown = build();
            let mut hidden = hidden_by_zz(build());

            assert!(acts(&mut shown, pressed), "shown: {pressed:?}");
            let quiet = |model: &Model| {
                let asks = (model.question().is_some(), model.login_entry().is_some());
                format!("{} {asks:?} {:?}", snapshot(model), model.cursor())
            };
            let before = quiet(&hidden);
            assert_eq!(code(&mut hidden, pressed), [], "hidden: {pressed:?}");
            assert_eq!(quiet(&hidden), before, "hidden: {pressed:?}");
            assert!(hidden.notice().is_some(), "hidden: {pressed:?}");
        }
    }

    fn opened_alone(stack: Stack) -> Model {
        let kind = match stack.kind {
            StackKind::Environment => return opened_among(vec![stack]),
            StackKind::BookLab => Some(Kind::BookLab(None)),
            StackKind::Lab => Some(Kind::LabcliLab),
            StackKind::Sonda => None,
        };
        let dir = stack.path.clone();
        Model::new(Start {
            lab: kind.map(|kind| Located { dir, kind }),
            chooser: false,
            ..start(vec![stack])
        })
    }

    fn on_services(stack: Stack) -> Model {
        let mut model = opened_alone(stack);
        with_services(&mut model, &["grafana", "loki"]);
        model
    }

    fn chapter_stack() -> Stack {
        Stack {
            kind: StackKind::BookLab,
            ..stack("ch1", &[])
        }
    }

    fn shell_opened(commands: &[Command]) -> Option<(Vec<OsString>, PathBuf)> {
        commands.iter().find_map(|command| match command {
            Command::TermOpen { args, dir, .. } => Some((args.clone(), dir.clone())),
            _ => None,
        })
    }

    #[test]
    fn b_restarts_the_selected_service_of_an_environment_or_a_chapter_after_a_question_naming_it() {
        let ws = "/ws/nobs-t-packt";
        let mut model = on_services(stack("nobs-t-packt", &[]));
        ch(&mut model, 'j');
        assert_eq!(ch(&mut model, 'b'), []);
        assert_eq!(model.question().unwrap().text(), "Restart loki? y/n");
        assert_eq!(
            model.question().unwrap().command(),
            Some(format!("nobs --environment{NO_BREAK}nobs-t-packt restart --yes loki").as_str())
        );
        assert_eq!(
            ch(&mut model, 'y'),
            [nobs(&["--environment", ws, "restart", "--yes", "loki"])]
        );

        let mut model = on_services(chapter_stack());
        ch(&mut model, 'b');
        assert_eq!(
            ch(&mut model, 'y'),
            [nobs(&[
                "--environment",
                "/ws/ch1",
                "docker",
                "restart",
                "--yes",
                "-s",
                "ch1",
                "grafana"
            ])]
        );
    }

    #[test]
    fn t_opens_a_shell_in_the_selected_service_in_the_terminal_pane_with_the_exec_command() {
        let mut model = on_services(stack("nobs-t-packt", &[]));
        let commands = ch(&mut model, 't');
        assert_eq!(
            shell_opened(&commands),
            Some((
                os(&[
                    "--environment",
                    "/ws/nobs-t-packt",
                    "exec",
                    "--yes",
                    "grafana",
                    "sh"
                ]),
                PathBuf::from("/ws/nobs-t-packt")
            ))
        );
        assert_eq!((model.tab(), model.focus()), (Tab::Terminal, Focus::Tabs));
        assert!(model.service_tabs().contains(&Tab::Terminal));
        assert!(model.drawn_session().is_some());
        let id = model.drawn_session().unwrap().id;
        model.apply(Update::TermEnded(id, 0));
        assert!(!model.service_tabs().contains(&Tab::Terminal));

        let mut model = on_services(chapter_stack());
        let (args, _) = shell_opened(&ch(&mut model, 't')).unwrap();
        assert_eq!(
            args,
            os(&[
                "--environment",
                "/ws/ch1",
                "docker",
                "exec",
                "--yes",
                "-s",
                "ch1",
                "grafana",
                "sh"
            ])
        );
    }

    #[test]
    fn restart_and_shell_are_refused_when_the_environment_denies_writes_and_not_offered_without_compose(
    ) {
        let environment = written(nobs_core::environment::Allow::Deny);
        let restart = nobs_core::actions::action("restart").unwrap();
        let Verdict::Deny(text) = nobs_core::actions::rule(Some(&environment), restart) else {
            panic!("restart is not denied");
        };
        assert!(text.starts_with("denied by nobs.toml: [actions] write = \"deny\""));
        let denied = Stack {
            environment: Some(environment),
            ..stack("nobs-t-packt", &[])
        };
        let mut model = on_services(denied);
        assert_eq!(ch(&mut model, 'b'), []);
        assert_eq!(model.notice(), Some(text.as_str()));
        assert!(menu_keys(&model).contains(&('b', true, Some(text.clone()))));
        assert_eq!(ch(&mut model, 't'), []);
        assert_eq!(model.notice(), Some(text.as_str()));
        assert_ne!(model.tab(), Tab::Terminal);
        assert!(menu_keys(&model).contains(&('t', true, Some(text.clone()))));

        let mut model = Model::new(start(vec![sonda_stack()]));
        code(&mut model, KeyCode::Enter);
        model.apply(every_service_up(0));
        ch(&mut model, 'a');
        let keys: Vec<char> = menu_keys(&model).iter().map(|row| row.0).collect();
        assert!(!keys.contains(&'b') && !keys.contains(&'t'), "{keys:?}");
        code(&mut model, KeyCode::Esc);
        assert_eq!(ch(&mut model, 'b'), []);
        assert_eq!(model.question(), None);
        assert!(shell_opened(&ch(&mut model, 't')).is_none());
    }

    #[test]
    fn k_on_the_first_service_selects_the_title_row_where_the_environment_actions_act_on_every_service(
    ) {
        let mut model = on_services(stack("nobs-t-packt", &[]));
        ch(&mut model, 'k');
        assert!(model.title_row());
        assert_eq!(ch(&mut model, 'b'), []);
        assert_eq!(model.notice(), Some("b works on a service row"));
        assert_eq!(model.question(), None);
        assert_eq!(
            ch(&mut model, 'u'),
            [nobs(&["--environment", "/ws/nobs-t-packt", "up", "--yes"])]
        );
        let up = ACTIONS.iter().find(|action| action.key == 'u').unwrap();
        assert_eq!(
            model.menu_words(up),
            "up: start every service of nobs-t-packt"
        );
        let restart = ACTIONS.iter().find(|action| action.key == 'b').unwrap();
        assert_eq!(model.menu_words(restart), "restart: restart grafana");
    }

    fn ready_in_menu(model: &Model, key: char) -> bool {
        menu_keys(model)
            .iter()
            .any(|(shown, _, reason)| *shown == key && reason.is_none())
    }

    fn screen_text(model: &Model) -> String {
        frame_at(model, 100, 30).join("\n")
    }

    fn written(write: nobs_core::environment::Allow) -> Environment {
        let mut environment = environment_located("infrahub").environment();
        environment.actions.write = write;
        environment.actions.written = true;
        environment
    }

    #[test]
    fn each_menu_word_says_what_really_happens_from_the_rule_the_confirm_flag_and_the_screen() {
        let word = |model: &Model, key: char| {
            let rows = model.menu_rows();
            let (action, reason) = rows.iter().find(|(action, _)| action.key == key).unwrap();
            crate::actions::menu_word(action, reason.is_some(), model)
        };
        let services = opened(&["nobs-t-packt"]);
        assert_eq!(word(&services, 'd'), "asks first");
        assert_eq!(word(&services, 'u'), "runs at once");
        assert_eq!(word(&services, 'X'), "asks first");
        let simulated = devices_model(environment_located("infrahub"));
        assert_eq!(word(&simulated, 'm'), "asks first");
        assert_eq!(word(&simulated, 'F'), "asks in a form");
        assert_eq!(word(&simulated, 'g'), "cannot run here");
        assert_eq!(word(&simulated, ' '), "cannot run here");
        let lab = lab_devices_model();
        assert_eq!(word(&lab, 'g'), "runs at once");
        let denied = on_services(Stack {
            environment: Some(written(nobs_core::environment::Allow::Deny)),
            ..stack("nobs-t-packt", &[])
        });
        assert_eq!(word(&denied, 'u'), "denied");

        let mut drawn = opened(&["nobs-t-packt"]);
        ch(&mut drawn, 'a');
        let screen = screen_text(&drawn);
        let down = screen
            .lines()
            .find(|line| line.contains("d  down"))
            .unwrap();
        assert!(down.contains("write · asks first"), "{screen}");
    }

    #[test]
    fn each_menu_row_says_what_the_rule_of_nobs_toml_does_with_it() {
        use nobs_core::environment::Allow;
        for (write, word) in [
            (Allow::Allow, "write · asks first "),
            (Allow::Ask, "write · asks first "),
            (Allow::Deny, "write · denied "),
        ] {
            let mut model = on_services(Stack {
                environment: Some(written(write)),
                ..stack("nobs-t-packt", &[])
            });
            ch(&mut model, 'a');
            let screen = screen_text(&model);
            let restart = screen
                .lines()
                .find(|line| line.contains("restart grafana"))
                .unwrap_or_else(|| panic!("{screen}"));
            assert!(restart.contains(&format!("  {word}")), "{screen}");
            let shell = screen
                .lines()
                .find(|line| line.contains("shell in grafana"))
                .unwrap_or_else(|| panic!("{screen}"));
            assert_eq!(
                shell.contains("write · asks first"),
                write == Allow::Ask,
                "{screen}"
            );
            let denied = screen.contains("    denied by nobs.toml: [actions] write = \"deny\"");
            assert_eq!(denied, write == Allow::Deny, "{screen}");
        }
    }

    #[test]
    fn under_ask_a_sonda_load_names_the_file_and_the_simulator_and_sends_nothing_until_y() {
        let mut model = sonda_tab();
        sonda_rows(&mut model);
        model.stacks[0].environment = Some(written(nobs_core::environment::Allow::Ask));
        for (answer, sent) in [
            ('n', vec![]),
            (
                'y',
                vec![data::Command::Load("q.yml".to_string(), granted())],
            ),
        ] {
            ch(&mut model, 'n');
            typed(&mut model, "q.yml");
            assert_eq!(code(&mut model, KeyCode::Enter), []);
            assert_eq!(model.sonda().prompt(), &Prompt::Load("q.yml".to_string()));
            let question = "load q.yml into the simulator at http://loc";
            assert!(
                screen_text(&model).contains(question),
                "{}",
                screen_text(&model)
            );
            let commands = ch(&mut model, answer);
            assert_eq!(
                commands,
                sent.into_iter().map(Command::Sonda).collect::<Vec<_>>()
            );
            assert_eq!(model.sonda().prompt(), &Prompt::None);
        }

        model.stacks[0].environment = Some(written(nobs_core::environment::Allow::Allow));
        ch(&mut model, 'n');
        typed(&mut model, "q.yml");
        assert_eq!(
            code(&mut model, KeyCode::Enter),
            [Command::Sonda(data::Command::Load(
                "q.yml".to_string(),
                granted()
            ))]
        );
    }

    #[test]
    fn esc_says_no_to_a_simulator_question_and_leaves_the_run_pane_open() {
        let mut model = sonda_that_asks();
        model.run_pane = true;
        ch(&mut model, 'd');
        assert!(model.open_question().is_some());

        assert_eq!(code(&mut model, KeyCode::Esc), []);

        assert_eq!(model.open_question(), None);
        assert!(model.run_pane());
    }

    #[test]
    fn a_denied_sonda_load_or_delete_shows_the_rule_and_sends_nothing() {
        let mut model = sonda_tab();
        sonda_rows(&mut model);
        model.stacks[0].environment = Some(written(nobs_core::environment::Allow::Deny));
        let Verdict::Deny(text) = crate::actions::verdict(&SONDA_ACTIONS[0], &model) else {
            panic!("scenario-load is not denied");
        };
        for key in ['n', 'd'] {
            assert_eq!(ch(&mut model, key), [], "{key}");
            assert_eq!(model.sonda().prompt(), &Prompt::None, "{key}");
            assert_eq!(model.notice(), Some(text.as_str()), "{key}");
        }
        assert_eq!(
            ch(&mut model, 'r'),
            [Command::Sonda(data::Command::Refresh)]
        );
    }

    #[test]
    fn a_sonda_load_or_delete_confirmed_after_the_rule_turned_to_deny_sends_nothing() {
        let mut model = sonda_tab();
        sonda_rows(&mut model);
        let deny = written(nobs_core::environment::Allow::Deny);
        let Verdict::Deny(text) = nobs_core::actions::rule(
            Some(&deny),
            nobs_core::actions::action("scenario-load").unwrap(),
        ) else {
            panic!("scenario-load is not denied");
        };
        let kept = model.stacks[0].environment.clone();
        ch(&mut model, 'n');
        typed(&mut model, "q.yml");
        model.stacks[0].environment = Some(deny.clone());
        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(model.notice(), Some(text.as_str()));

        model.stacks[0].environment = kept;
        ch(&mut model, 'd');
        assert!(matches!(model.sonda().prompt(), Prompt::Delete(_)));
        model.stacks[0].environment = Some(deny);
        assert_eq!(ch(&mut model, 'y'), []);
        assert_eq!(model.sonda().prompt(), &Prompt::None);
    }

    #[test]
    fn a_change_the_rule_asks_for_asks_first_with_its_whole_command() {
        let mut model = nodes_model(&fixture("project-two-node"));
        let actions = &mut model.environment.as_mut().unwrap().actions;
        actions.write = nobs_core::environment::Allow::Ask;
        actions.written = true;
        assert_eq!(ch(&mut model, 'R'), []);
        let text = model.question().unwrap().text();
        assert!(
            text.starts_with("Write the containerlab files of "),
            "{text}"
        );
        let command = model.question().unwrap().command().unwrap();
        assert!(command.starts_with("nobs "), "{command}");
        assert!(command.ends_with(" project render --yes"), "{command}");
    }

    #[test]
    fn the_overview_names_the_reach_of_the_environment_and_nothing_without_one() {
        let simulated = devices_model(environment_located("infrahub"));
        assert!(screen_text(&simulated).contains("reach        simulated"));
        let mut lab = environment_located("infrahub");
        let Kind::Environment(environment) = &mut lab.kind else {
            panic!("not an environment");
        };
        environment.devices.reach = nobs_core::environment::Reach::Ssh;
        let mut ssh = devices_model(lab);
        assert!(screen_text(&ssh).contains("reach        ssh"));
        ssh.environment = None;
        assert!(!screen_text(&ssh).contains("reach "));
    }

    fn menu_keys(model: &Model) -> Vec<(char, bool, Option<String>)> {
        model
            .menu_rows()
            .into_iter()
            .map(|(action, reason)| (action.key, action.writes(), reason))
            .collect()
    }

    #[test]
    fn a_and_space_open_the_action_menu_of_the_selected_thing_on_each_workbench() {
        for opener in ['a', ' '] {
            let cases = [
                (
                    lab_devices_model(),
                    &['m', 'g', 's', 'G', 'P', 't', 'F', ' '][..],
                ),
                (
                    opened(&["nobs-t-packt"]),
                    &['u', 'd', 'X', 'R', 'p', 's', 'b', 't'],
                ),
                (
                    nodes_model(&fixture("book-lab")),
                    &['D', 'X', 'P', 'R', 'U', 'B', 'S'],
                ),
                (observability_model(Vec::new()), &[' ']),
            ];
            for (mut model, keys) in cases {
                assert_eq!(model.menu(), None);

                assert_eq!(ch(&mut model, opener), []);

                assert_eq!(model.menu(), Some(0), "{opener:?}");
                let shown: Vec<char> = menu_keys(&model).iter().map(|row| row.0).collect();
                assert_eq!(shown, keys, "{:?}", model.workbench());
            }
        }
    }

    #[test]
    fn enter_in_the_action_menu_runs_the_chosen_action_by_the_path_of_its_key() {
        let mut direct = lab_devices_model();
        let mut menu = lab_devices_model();
        let at = menu_keys(&menu)
            .iter()
            .position(|row| row.0 == 'g')
            .unwrap();
        ch(&mut menu, 'a');
        for _ in 0..at {
            ch(&mut menu, 'j');
        }

        let chosen = code(&mut menu, KeyCode::Enter);
        let pressed = ch(&mut direct, 'g');

        assert!(!pressed.is_empty() || direct.login_entry().is_some());
        assert_eq!(format!("{chosen:?}"), format!("{pressed:?}"));
        assert_eq!(snapshot(&menu), snapshot(&direct));
        assert_eq!(menu.login_entry().is_some(), direct.login_entry().is_some());
        assert_eq!(menu.menu(), None);
    }

    #[test]
    fn a_dim_row_of_the_action_menu_gives_its_reason_and_does_not_run() {
        let mut model = hidden_by_zz(lab_devices_model());
        let first = menu_keys(&model).remove(0);
        assert_eq!(first, ('m', true, Some("m works on a device".to_string())));
        ch(&mut model, 'a');
        let before = snapshot(&model);

        assert_eq!(code(&mut model, KeyCode::Enter), []);

        assert_eq!(model.notice(), Some("m works on a device"));
        assert_eq!(snapshot(&model), before);
        assert!(model.question().is_none() && model.login_entry().is_none());
    }

    fn every_place() -> Vec<(&'static str, Model)> {
        let sonda = opened_alone(sonda_stack());
        vec![
            ("devices", lab_devices_model()),
            ("services", opened(&["nobs-t-packt"])),
            ("sonda", sonda),
            ("lab", nodes_model(&fixture("book-lab"))),
            ("observability", observability_model(Vec::new())),
            ("chooser", chooser(&["nobs-t-packt", "nobs-t-other"])),
        ]
    }

    #[test]
    fn the_short_help_names_under_move_and_open_exactly_the_go_and_move_keys_that_act_here() {
        let acts_here = |index: usize, pressed: KeyCode| {
            let (_, mut model) = every_place().swap_remove(index);
            let before = frame(&model);
            let commands = code(&mut model, pressed);
            model.clear_notice();
            !commands.is_empty() || model.take_pick().is_some() || frame(&model) != before
        };
        for (index, (place, mut model)) in every_place().into_iter().enumerate() {
            ch(&mut model, '?');
            let help = crate::screen::help_text(&model);
            let group = |name: &str| -> Vec<String> {
                help.iter()
                    .skip_while(|line| *line != name)
                    .skip(1)
                    .take_while(|line| line.starts_with(' '))
                    .map(|line| line.trim().to_string())
                    .collect()
            };
            let (moves, opens) = (group("move"), group("open"));
            let named = |start: &str| moves.iter().filter(|line| line.starts_with(start)).count();
            let steps =
                acts_here(index, KeyCode::Char('j')) || acts_here(index, KeyCode::Char('k'));

            assert_eq!(named("j/k") == 1, steps, "{place}: {help:?}");
            assert_eq!(
                named("Tab") == 1,
                acts_here(index, KeyCode::Tab),
                "{place}: {help:?}"
            );
            assert_eq!(
                named("← h Esc") == 1,
                acts_here(index, KeyCode::Esc),
                "{place}: {help:?}"
            );
            assert_eq!(
                moves.len(),
                named("j/k") + named("Tab") + named("← h Esc"),
                "{place}"
            );
            assert_eq!(
                opens.len(),
                usize::from(acts_here(index, KeyCode::Enter)),
                "{place}: {help:?}"
            );
            assert!(
                opens.iter().all(|line| line.starts_with("→ l Enter ")),
                "{place}: {help:?}"
            );
            assert!(help.len() <= 15, "{place}: {help:?}");
        }
    }

    fn frame_at(model: &Model, width: u16, height: u16) -> Vec<String> {
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| crate::screen::draw(frame, model))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn the_short_help_drawn_at_60_by_15_ends_with_a_all_actions_when_the_act_group_does_not_fit() {
        let mut model = nodes_model(&fixture("book-lab"));
        ch(&mut model, '?');

        let rows = frame_at(&model, 60, 15);

        let screen = rows.join("\n");
        let inside: Vec<&String> = rows
            .iter()
            .skip_while(|row| !row.contains("╭ keys"))
            .take_while(|row| !row.contains('╰'))
            .collect();
        assert!(rows.iter().any(|row| row.contains('╰')), "{screen}");
        let last = inside.last().unwrap();
        assert!(last.contains("a all actions"), "{screen}");
    }

    #[test]
    fn the_sonda_keys_are_in_the_key_line_the_short_help_and_the_action_menu() {
        let mut model = sonda_tab();
        model.apply(Update::Sonda(data::Update {
            at: Instant::now(),
            list: Ok(TWO.to_string()),
            selected: None,
        }));
        let line = crate::screen::key_line(&model, 100).concat();
        assert!(line.contains("n load"), "{line}");
        ch(&mut model, '?');
        let help = crate::screen::help_text(&model);
        for hint in ["n load", "d delete", "r refresh"] {
            assert!(help.contains(&format!("  {hint}")), "{help:?}");
        }
        code(&mut model, KeyCode::Esc);

        let rows: Vec<(char, bool)> = menu_keys(&model).iter().map(|row| (row.0, row.1)).collect();
        assert_eq!(rows, [('n', true), ('d', true), ('r', false)]);

        ch(&mut model, 'a');
        code(&mut model, KeyCode::Enter);
        assert_eq!(model.sonda().prompt(), &Prompt::Path(String::new()));
    }

    #[test]
    fn every_known_key_in_every_place_changes_something_or_says_where_it_works() {
        let keys = every_key();
        let places = || {
            let mut places = every_place();
            let mut run = lab_devices_model();
            ch(&mut run, 'o');
            places.push(("run pane", run));
            places
        };
        for (index, (place, _)) in places().into_iter().enumerate() {
            for pressed in &keys {
                let (_, mut model) = places().swap_remove(index);
                let before = frame(&model);

                let commands = code(&mut model, *pressed);

                let acted =
                    !commands.is_empty() || model.take_pick().is_some() || frame(&model) != before;
                assert!(
                    acted || model.notice().is_some(),
                    "{place}: {pressed:?} is silent"
                );
            }
        }
    }

    pub(crate) struct Scene {
        pub(crate) name: String,
        pub(crate) build: Box<dyn Fn() -> Model>,
        pub(crate) size: (u16, u16),
    }

    impl Scene {
        pub(crate) fn settled(&self) -> Model {
            let mut walk = Walk::of(self, "settled", None);
            walk.settle();
            walk.model
        }
    }

    pub(crate) fn answer_to(model: &mut Model, pressed: KeyEvent) -> Answer {
        take_key(model, pressed)
    }

    pub(crate) fn with_an_error_and_the_run_pane(mut model: Model) -> Model {
        model.fail("a source", "refused".to_string());
        model.run_pane = true;
        model
    }

    pub(crate) fn from_the_source_service(mut model: Model) -> Model {
        model.source_service = Some(status::Service::Sot);
        model
    }

    pub(crate) fn rename(model: &mut Model, name: fn(&str) -> String) {
        let put = |text: &mut String| *text = name(text);
        let put_path = |path: &mut PathBuf| *path = PathBuf::from(name(&path.to_string_lossy()));
        let labels = |labels: &mut BTreeMap<String, String>| {
            for key in ["device", "alertname"] {
                labels.get_mut(key).into_iter().for_each(put);
            }
        };

        if let Some(lab) = &mut model.lab {
            put_path(&mut lab.dir);
            if let Kind::Environment(environment) = &mut lab.kind {
                put(&mut environment.name);
            }
        }
        model.topology.iter_mut().for_each(put_path);
        for stack in &mut model.stacks {
            put(&mut stack.name);
            put_path(&mut stack.path);
        }
        let sonda = status::row(status::Service::Sonda).compose;
        for shown in model.services.iter_mut().filter(|row| row.name != sonda) {
            put(&mut shown.name);
        }
        if let Some(logs) = &mut model.logs {
            put(&mut logs.service);
        }
        for row in model.sonda.rows_mut() {
            put(&mut row.name);
        }
        for device in &mut model.devices {
            put(&mut device.name);
            for fact in [&mut device.kind, &mut device.site, &mut device.role] {
                fact.iter_mut().for_each(put);
            }
            for session in &mut device.sessions {
                put(&mut session.peer);
                session.afi_safi.iter_mut().for_each(put);
            }
        }
        for node in &mut model.nodes {
            put(&mut node.name);
            put(&mut node.kind);
        }
        for sample in model.metrics.iter_mut().flatten() {
            labels(&mut sample.labels);
        }
        for alert in &mut model.alerts {
            labels(&mut alert.labels);
        }
        model.device_filter.text.iter_mut().for_each(put);
        for held in model
            .device_logs
            .lines
            .iter_mut()
            .chain(&mut model.lab_logs.lines)
        {
            put(&mut held.device);
        }
        if let Some(Target::Device(device)) = model.asked.as_mut().map(|asked| &mut asked.target) {
            put(device);
        }
        if let Some(flap) = &mut model.flap {
            put(&mut flap.device);
        }
    }

    #[derive(Debug, PartialEq)]
    pub(crate) struct Difference {
        pub(crate) state: String,
        pub(crate) part: &'static str,
        pub(crate) step: usize,
        pub(crate) pressed: KeyEvent,
        pub(crate) chosen: Option<char>,
        pub(crate) notice: Option<String>,
    }

    #[derive(Default)]
    pub(crate) struct Compared {
        pub(crate) idle: usize,
        pub(crate) differences: Vec<Difference>,
    }

    struct Walk<'a> {
        model: Model,
        state: &'a Scene,
        part: &'static str,
        step: usize,
        frame: Option<Buffer>,
    }

    fn cannot_work(model: &Model, code: KeyCode, notice: &str) -> bool {
        notice.ends_with(": nothing to do here")
            || notice.ends_with(" is not a key here: ? shows the keys")
            || keymap::idle_text(model, code).as_deref() == Some(notice)
    }

    impl Walk<'_> {
        fn of<'a>(state: &'a Scene, part: &'static str, frame: Option<Buffer>) -> Walk<'a> {
            Walk {
                model: (state.build)(),
                state,
                part,
                step: 0,
                frame,
            }
        }

        fn settle(&mut self) {
            let (width, height) = self.state.size;
            self.model
                .tick(self.model.now, self.model.wall, self.state.size);
            crate::measure(&mut self.model, Rect::new(0, 0, width, height));
        }

        fn draw(&mut self) -> Buffer {
            let notice = self.model.notice.take();
            self.settle();
            let (width, height) = self.state.size;
            let drawn = painted_on(width, height, |frame| {
                crate::screen::draw(frame, &self.model);
            });
            self.model.notice = notice;
            drawn
        }

        fn without_the_menu(&mut self) -> Buffer {
            let menu = self.model.menu.take();
            let drawn = self.draw();
            self.model.menu = menu;
            drawn
        }

        fn press(&mut self, pressed: KeyEvent, compared: &mut Compared) -> bool {
            self.step += 1;
            let kept = self.frame.take();
            let row = self.model.menu.filter(|_| pressed.code == KeyCode::Enter);
            let chosen = row.and_then(|row| Some(self.model.menu_rows().get(row)?.0.key));
            let before = if row.is_some() {
                Some(self.without_the_menu())
            } else {
                self.settle();
                let open = self.model.takes_notice(pressed);
                open.then(|| kept.unwrap_or_else(|| self.draw()))
            };
            let commands = handle(&mut self.model, pressed);
            let notice = self.model.notice.clone();
            let cannot = notice
                .as_deref()
                .is_some_and(|notice| cannot_work(&self.model, pressed.code, notice));
            let silent = commands.is_empty()
                && self.model.take_pick().is_none()
                && self.model.question.is_none()
                && (cannot || notice.is_none());
            let after = (silent && before.is_some()).then(|| self.draw());
            let unchanged = after.is_some() && after == before;
            self.frame = after;
            let idle = commands.is_empty() && notice.is_some();
            compared.idle += usize::from(idle);
            if cannot != unchanged {
                compared.differences.push(Difference {
                    state: self.state.name.clone(),
                    part: self.part,
                    step: self.step,
                    pressed,
                    chosen,
                    notice,
                });
            }
            idle
        }
    }

    pub(crate) fn every_key() -> Vec<KeyCode> {
        let mut keys = Vec::new();
        for pressed in keymap::KEYS
            .iter()
            .flat_map(|key| key.codes)
            .copied()
            .chain(ACTIONS.iter().map(|action| KeyCode::Char(action.key)))
            .chain([KeyCode::Char('z'), KeyCode::Char('w')])
        {
            if !keys.contains(&pressed) {
                keys.push(pressed);
            }
        }
        keys
    }

    fn sixty_keys() -> [KeyCode; 60] {
        use KeyCode::{BackTab, Char, Down, Enter, Esc, PageDown, PageUp, Tab, Up};
        [
            Char('j'),
            Char('j'),
            Char('k'),
            Down,
            PageDown,
            Up,
            PageUp,
            Enter,
            Char('j'),
            Char('k'),
            Char(']'),
            Char('j'),
            Char('k'),
            Char('n'),
            Char('N'),
            Char('v'),
            Char(']'),
            Char('j'),
            Char('f'),
            Char('k'),
            Char('f'),
            Char(']'),
            Char('-'),
            Char('+'),
            Char('j'),
            Enter,
            Char('j'),
            PageDown,
            Esc,
            Tab,
            Char('j'),
            Char('['),
            BackTab,
            Char('k'),
            Char('/'),
            Char('l'),
            Enter,
            Char('j'),
            Char('k'),
            Esc,
            Char('o'),
            Char('j'),
            Char('f'),
            Char('k'),
            Tab,
            Char('o'),
            Char('x'),
            Char('c'),
            Char('3'),
            Char('j'),
            Char(']'),
            Char('j'),
            Tab,
            Enter,
            Char('2'),
            Char('k'),
            Enter,
            Esc,
            Char('1'),
            Esc,
        ]
    }

    pub(crate) fn compare(states: impl IntoIterator<Item = Scene>) -> Compared {
        use KeyCode::{BackTab, Char, Down, Enter, Esc, PageDown, PageUp, Tab, Up};
        let mut compared = Compared::default();
        for state in states {
            let compared = &mut compared;
            let first = Some(Walk::of(&state, "first frame", None).draw());
            for pressed in every_key() {
                let mut walk = Walk::of(&state, "alone", first.clone());
                walk.press(key(pressed), compared);
                let notice = walk.model.notice.clone();
                for kind in [KeyEventKind::Repeat, KeyEventKind::Release] {
                    let event = KeyEvent::new_with_kind(pressed, KeyModifiers::NONE, kind);
                    handle(&mut walk.model, event);
                    assert_eq!(walk.model.notice, notice, "{}: {event:?}", state.name);
                }
            }
            for pair in [
                [Char('j'), Char('k')],
                [Down, Up],
                [PageDown, PageUp],
                [Char('n'), Char('N')],
                [Tab, BackTab],
                [Char(']'), Char('[')],
                [Esc, Esc],
            ] {
                let mut walk = Walk::of(&state, "pair", first.clone());
                for pressed in pair {
                    for _ in 0..40 {
                        if walk.press(key(pressed), compared) {
                            break;
                        }
                    }
                }
            }
            let mut walk = Walk::of(&state, "sixty", first);
            for pressed in sixty_keys() {
                walk.press(key(pressed), compared);
            }
            let with_menu = || {
                let mut walk = Walk::of(&state, "menu", None);
                walk.settle();
                ch(&mut walk.model, 'a');
                walk
            };
            let mut walk = with_menu();
            let rows = walk.model.menu.map_or(0, |_| walk.model.menu_rows().len());
            for row in 0..rows {
                walk.press(key(Char('j')), compared);
                let mut walk = with_menu();
                typed(&mut walk.model, &"j".repeat(row));
                walk.press(key(Enter), compared);
            }
        }
        compared
    }

    fn service_shell() -> Model {
        let mut model = on_services(stack("nobs-t-packt", &[]));
        ch(&mut model, 't');
        let id = model.drawn_session().unwrap().id;
        let lines = "line\r\n".repeat(60).into_bytes();
        model.apply(Update::TermOutput(id, lines));
        handle(&mut model, with(KeyCode::Char(']'), KeyModifiers::CONTROL));
        model
    }

    pub(crate) fn more_states() -> Vec<Scene> {
        let state = |name: &str, build: Box<dyn Fn() -> Model>| Scene {
            name: name.to_string(),
            build,
            size: (100, 30),
        };
        let after = |build: fn() -> Model, keys: &'static str| -> Box<dyn Fn() -> Model> {
            Box::new(move || {
                let mut model = build();
                typed(&mut model, keys);
                model
            })
        };
        let with_rows: fn() -> Model = || {
            let mut model = sonda_tab();
            sonda_rows(&mut model);
            model
        };
        let services: fn() -> Model = || on_services(stack("nobs-t-packt", &[]));
        let denied: fn() -> Model = || {
            on_services(Stack {
                environment: Some(written(nobs_core::environment::Allow::Deny)),
                ..stack("nobs-t-packt", &[])
            })
        };
        let sonda_denied: fn() -> Model = || {
            let mut model = sonda_tab();
            sonda_rows(&mut model);
            model.stacks[0].environment = Some(written(nobs_core::environment::Allow::Deny));
            model
        };
        let external: fn() -> Model = || {
            let mut environment = environment_located("infrahub").environment();
            environment.services.host = Host::External;
            let mut model = opened_among(vec![Stack {
                environment: Some(environment),
                ..stack("ext", &[])
            }]);
            model.apply(listing(0, Ok(vec![row("prometheus", EXTERNAL)])));
            model
        };
        let external_tabs: fn() -> Model = || {
            let mut environment = environment_located("infrahub").environment();
            environment.services.host = Host::External;
            let mut model = opened_among(vec![Stack {
                environment: Some(environment),
                ..stack("ext", &[])
            }]);
            model.apply(listing(0, Ok(vec![row("prometheus", EXTERNAL)])));
            code(&mut model, KeyCode::Enter);
            model
        };
        let tabless: fn() -> Model = || {
            let mut model = opened(&["nobs-t-packt"]);
            model.apply(listing(0, Ok(Vec::new())));
            model
        };
        let title_without_services: fn() -> Model = || {
            let mut model = on_services(stack("nobs-t-packt", &[]));
            ch(&mut model, 'k');
            model.apply(listing(0, Ok(Vec::new())));
            model
        };
        let failed: fn() -> Model = || {
            let mut model = lab_devices_model();
            model.apply(Update::Devices(Err("refused".to_string())));
            model
        };
        let running_action: fn() -> Model = || {
            let mut model = on_services(stack("nobs-t-packt", &[]));
            ch(&mut model, 'u');
            model
        };
        let filtered_up: fn() -> Model = || {
            let mut model = logs_open("grafana");
            let lines = timed(&["l1", "l2", "a", "b", "c", "d", "e", "f"]);
            model.apply(Update::Logs(0, "grafana".to_string(), Ok(lines)));
            typed(&mut model, "kkkkkkk");
            filtered(&mut model, "l");
            model
        };
        let filtered_device_logs: fn() -> Model = || {
            let mut model = devices_model(environment_located("infrahub"));
            let texts = ["l1", "l2", "a", "b", "c", "d", "e", "f"];
            let lines = (0..).zip(texts).map(|(at, text)| log_line(at, text));
            model.apply(Update::DeviceLogs("srl1".to_string(), Ok(lines.collect())));
            code(&mut model, KeyCode::Enter);
            typed(&mut model, "[jjjjjjj");
            filtered(&mut model, "l");
            model
        };
        let closed_shell: fn() -> Model = || {
            let mut model = service_shell();
            let id = model.drawn_session().unwrap().id;
            model.apply(Update::TermEnded(id, 1));
            model
        };
        let no_login: fn() -> Model = || asking(None, None);
        let hidden: fn() -> Model = || hidden_by_zz(lab_devices_model());
        let first_chooser: fn() -> Model = || chooser(&["nobs-t-packt"]);
        let empty_chooser: fn() -> Model = || chooser(&[]);
        let mut states: Vec<Scene> = every_place()
            .iter()
            .enumerate()
            .map(|(index, (name, _))| {
                state(name, Box::new(move || every_place().swap_remove(index).1))
            })
            .collect();
        states.extend([
            state("run pane", after(lab_devices_model, "o")),
            state("run pane, services", after(services, "o")),
            state("chooser of one", after(first_chooser, "")),
            state("chooser of none", after(empty_chooser, "")),
            state("a service terminal", after(service_shell, "")),
            state("a service terminal, closed", after(closed_shell, "")),
            state("chooser over sonda", after(sonda_tab, "e")),
            state(
                "chooser over sonda, a scenario selected",
                after(with_rows, "e"),
            ),
            state("sonda, no rows", after(sonda_tab, "")),
            state("sonda, two rows", after(with_rows, "")),
            state("sonda, denied", after(sonda_denied, "")),
            state("sonda, a path", after(with_rows, "nq")),
            state("sonda, a delete", after(with_rows, "d")),
            state("sonda, a path and the run pane", after(with_rows, "on")),
            state("services", after(services, "")),
            state("services, title row", after(services, "k")),
            state("services, denied", after(denied, "")),
            state("services, a question", after(services, "d")),
            state("services, a running action", after(running_action, "")),
            state("services, quit asked", after(running_action, "q")),
            state("external services", after(external, "")),
            state("external services, tabs", after(external_tabs, "")),
            state("no tabs", after(tabless, "")),
            state("title row, no services", after(title_without_services, "")),
            state("an error", after(failed, "")),
            state(
                "services logs, filtered after a scroll",
                after(filtered_up, ""),
            ),
            state(
                "device logs, filtered after a scroll",
                after(filtered_device_logs, ""),
            ),
            state("a login entry", after(no_login, "g")),
            state("a login entry with text", after(no_login, "gab")),
            state("a command entry", after(lab_devices_model, "s")),
            state("a filter entry", after(lab_devices_model, "/s")),
            state("no device matches", after(hidden, "")),
            state("the help", after(lab_devices_model, "?")),
            state("the full help", after(lab_devices_model, "??")),
            state("the menu", after(lab_devices_model, "a")),
            Scene {
                size: (50, 10),
                ..state("too small", after(lab_devices_model, ""))
            },
        ]);
        states
    }

    #[test]
    fn a_key_with_control_or_alt_never_says_that_it_cannot_work_and_shift_changes_nothing() {
        let mut compared = Compared::default();
        for state in more_states() {
            let first = Some(Walk::of(&state, "first frame", None).draw());
            for pressed in every_key() {
                for modifiers in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
                    let mut walk = Walk::of(&state, "alone", None);
                    walk.settle();
                    handle(&mut walk.model, KeyEvent::new(pressed, modifiers));
                    let notice = walk.model.notice().unwrap_or_default();
                    assert!(
                        !cannot_work(&walk.model, pressed, notice),
                        "{}: {modifiers:?} {pressed:?}",
                        state.name
                    );
                }
                let shifted = KeyEvent::new(pressed, KeyModifiers::SHIFT);
                Walk::of(&state, "alone", first.clone()).press(shifted, &mut compared);
            }
        }
        assert_eq!(compared.differences, []);
    }

    #[test]
    fn in_the_sonda_menu_d_without_a_selected_scenario_is_dim_and_enter_shows_why() {
        let mut model = sonda_tab();
        assert!(model.sonda().selected().is_none());
        ch(&mut model, 'a');
        let rows = menu_keys(&model);
        assert_eq!(rows[1].0, 'd');
        assert_eq!(rows[1].2.as_deref(), Some(SCENARIO));

        ch(&mut model, 'j');
        assert_eq!(code(&mut model, KeyCode::Enter), []);

        assert_eq!(model.notice(), Some(SCENARIO));
        assert_eq!(model.sonda().prompt(), &Prompt::None);
    }

    #[test]
    fn the_menu_row_of_the_logs_says_what_it_does_now() {
        let following: fn() -> Model = || {
            let mut model = logs_open("grafana");
            model.apply(Update::Logs(0, "grafana".to_string(), Ok(timed(&["one"]))));
            model
        };
        let paused: fn() -> Model = || {
            let mut model = logs_open("grafana");
            model.apply(Update::Logs(0, "grafana".to_string(), Ok(timed(&["one"]))));
            ch(&mut model, 'f');
            model
        };
        let services: fn() -> Model = || on_services(stack("nobs-t-packt", &[]));
        let services_run_pane: fn() -> Model = || {
            let mut model = on_services(stack("nobs-t-packt", &[]));
            ch(&mut model, 'o');
            model
        };
        let devices_run_pane: fn() -> Model = || {
            let mut model = lab_devices_model();
            ch(&mut model, 'o');
            model
        };
        let lab_run_pane: fn() -> Model = || {
            let mut model = nodes_model(&fixture("book-lab"));
            ch(&mut model, 'o');
            model
        };
        let closed_device: fn() -> Model = || {
            let (mut model, id) = typing_in_srl1();
            model.apply(Update::TermEnded(id, 0));
            model
        };
        let closed_device_in_the_list: fn() -> Model = || {
            let (mut model, id) = typing_in_srl1();
            model.apply(Update::TermEnded(id, 0));
            code(&mut model, KeyCode::Esc);
            assert_eq!(model.focus(), Focus::List);
            model
        };
        let closed_service: fn() -> Model = || {
            let mut model = service_shell();
            let id = model.drawn_session().unwrap().id;
            model.apply(Update::TermEnded(id, 1));
            model
        };
        let live_device: fn() -> Model = || {
            let (mut model, _) = typing_in_srl1();
            handle(&mut model, with(KeyCode::Char(']'), KeyModifiers::CONTROL));
            model
        };
        let pause = "logs: pause the logs of grafana";
        let follow = "logs: follow the logs of grafana";
        let idle = Some("f logs: nothing to do here");
        let cases = [
            ("following", following, 'f', pause, None),
            ("paused", paused, 'f', follow, None),
            ("the list", services, 'f', follow, None),
            ("no lines", || logs_open("grafana"), 'f', pause, idle),
            ("a service terminal", service_shell, 'f', follow, idle),
            (
                "run pane, services",
                services_run_pane,
                'f',
                follow,
                Some("f logs: Esc back to the list first"),
            ),
            (
                "run pane, services",
                services_run_pane,
                'b',
                "restart: restart grafana",
                Some("b restart: Esc back to the list first"),
            ),
            (
                "run pane, devices",
                devices_run_pane,
                'g',
                "fetch",
                Some("g fetch: Esc back to the list first"),
            ),
            (
                "run pane, devices",
                devices_run_pane,
                't',
                "type in the terminal",
                Some("t type in the terminal: Esc back to the list first"),
            ),
            (
                "run pane, lab",
                lab_run_pane,
                'S',
                "show",
                Some("S show: Esc back to the list first"),
            ),
            (
                "no session",
                lab_devices_model,
                't',
                "type in the terminal",
                None,
            ),
            ("closed session", closed_device, 't', "connect again", None),
            (
                "live session",
                live_device,
                't',
                "type in the terminal",
                None,
            ),
            (
                "live shell",
                service_shell,
                't',
                "shell: type in the terminal",
                None,
            ),
            (
                "closed session, the list",
                closed_device_in_the_list,
                't',
                "connect again",
                None,
            ),
            (
                "no shell",
                services,
                't',
                "shell: open a shell in grafana",
                None,
            ),
            (
                "closed shell",
                closed_service,
                't',
                "shell: connect again",
                None,
            ),
        ];
        let mut wrong = Vec::new();
        for (name, build, pressed, words, reason) in cases {
            let mut model: Model = build();
            let rows = model.menu_rows();
            let at = rows
                .iter()
                .position(|(action, _)| action.key == pressed)
                .unwrap_or_else(|| panic!("{name}: no row of {pressed}"));
            let (action, blocked) = &rows[at];
            let shown = (model.menu_words(action), blocked.as_deref());
            if shown != (words.to_string(), reason) {
                wrong.push(format!("{name}, {pressed}: {shown:?}"));
                continue;
            }
            if let Some(reason) = reason {
                ch(&mut model, 'a');
                typed(&mut model, &"j".repeat(at));
                let before = snapshot(&model);
                assert_eq!(code(&mut model, KeyCode::Enter), [], "{name}");
                assert_eq!(model.notice(), Some(reason), "{name}");
                assert_eq!(snapshot(&model), before, "{name}");
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");

        for (build, word, now) in [(following, "pause", false), (paused, "follow", true)] {
            let mut model = build();
            let line = crate::screen::key_line(&model, 100).concat();
            assert!(line.contains(&format!("f {word}")), "{line}");
            ch(&mut model, 'a');
            let screen = screen_text(&model);
            assert!(screen.contains(&format!("{word} the logs of")), "{screen}");
            let row = model
                .menu_rows()
                .iter()
                .position(|(action, _)| action.key == 'f');
            typed(&mut model, &"j".repeat(row.unwrap()));
            assert_eq!(code(&mut model, KeyCode::Enter), [Command::Follow(now)]);
        }
    }

    #[test]
    fn enter_on_every_row_of_every_action_menu_acts_or_says_something() {
        for (index, (place, _)) in every_place().into_iter().enumerate() {
            let (_, model) = every_place().swap_remove(index);
            for row in 0..model.menu_rows().len() {
                let (_, mut model) = every_place().swap_remove(index);
                let before = frame(&model);
                ch(&mut model, 'a');
                for _ in 0..row {
                    ch(&mut model, 'j');
                }

                let commands = code(&mut model, KeyCode::Enter);

                let acted = !commands.is_empty() || frame(&model) != before;
                assert!(
                    acted || model.notice().is_some(),
                    "{place}: row {row} is silent"
                );
            }
        }
    }

    #[test]
    fn an_action_key_in_the_focused_run_pane_says_why_it_does_not_run() {
        let cases = [
            ('g', "g fetch: Esc back to the list first"),
            ('m', crate::actions::ENVIRONMENT),
            ('u', "u works on an environment"),
        ];
        for (pressed, notice) in cases {
            let mut model = lab_devices_model();
            ch(&mut model, 'o');
            assert_eq!(model.focus(), Focus::Run);
            let before = snapshot(&model);

            assert_eq!(ch(&mut model, pressed), [], "{pressed}");

            assert_eq!(model.notice(), Some(notice), "{pressed}");
            assert_eq!(snapshot(&model), before, "{pressed}");
            assert!(
                model.run().is_none() && model.question().is_none(),
                "{pressed}"
            );
        }
    }

    #[test]
    fn the_full_help_of_the_chooser_names_only_the_keys_of_the_chooser() {
        let mut model = chooser(&["nobs-t-packt", "nobs-t-other"]);
        ch(&mut model, '?');
        ch(&mut model, '?');
        assert!(model.help_all());
        let keys = |model: &Model| -> Vec<String> {
            crate::screen::help_text(model)
                .iter()
                .map(|line| line.split("  ").next().unwrap_or_default().to_string())
                .collect()
        };

        assert_eq!(keys(&model), ["j/k", "→ l Enter", "q", "?"]);

        model.fail("a source", "refused".to_string());
        assert_eq!(keys(&model), ["j/k", "→ l Enter", "q", "?", "x"]);
    }

    #[test]
    fn the_bottom_line_holds_at_most_six_hints_and_ends_with_a_actions_and_question_mark_help() {
        for (place, model) in every_place() {
            for width in [60, 100] {
                let line = crate::screen::key_line(&model, width).join("");
                let hints: Vec<&str> = line.trim().split("  ").collect();

                assert!(hints.len() <= 6, "{place} {width}: {line}");
                assert!(
                    hints.ends_with(&["a actions", "? help"]),
                    "{place} {width}: {line}"
                );
            }
        }
    }

    #[test]
    fn the_first_question_mark_shows_the_keys_that_act_now_in_groups_and_the_second_every_key() {
        for (place, mut model) in every_place() {
            ch(&mut model, '?');
            let short = crate::screen::help_text(&model);
            let groups: Vec<&str> = short
                .iter()
                .filter(|line| !line.starts_with(' '))
                .map(String::as_str)
                .collect();

            assert!(model.help(), "{place}");
            assert!(short.len() <= 15, "{place}: {short:?}");
            assert_eq!(groups.first(), Some(&"move"), "{place}: {short:?}");
            assert!(
                groups
                    .iter()
                    .all(|group| ["move", "open", "act"].contains(group)),
                "{place}: {short:?}"
            );
            assert!(groups.contains(&"act"), "{place}: {short:?}");

            ch(&mut model, '?');
            let full = crate::screen::help_text(&model);

            assert!(model.help(), "{place}");
            assert_ne!(full, short, "{place}");

            ch(&mut model, '?');

            assert!(!model.help(), "{place}");
        }
    }

    #[test]
    fn a_key_that_does_nothing_here_says_so_in_the_bottom_line() {
        let mut nodes = nodes_model(&fixture("book-lab"));
        code(&mut nodes, KeyCode::Tab);
        assert_eq!(nodes.focus(), Focus::Tabs);
        let mut top = lab_devices_model();
        let mut tabless = opened(&["nobs-t-packt"]);
        tabless.apply(listing(0, Ok(Vec::new())));
        assert!(!tabless.services_list_tabs());
        let mut elsewhere = lab_devices_model();
        let mut unmet = devices_model(environment_located("infrahub"));
        let cases: [(&mut Model, KeyCode, &str); 5] = [
            (&mut nodes, KeyCode::Enter, "nothing to open here"),
            (&mut top, KeyCode::Esc, "already at the top"),
            (&mut tabless, KeyCode::Tab, "no tabs here"),
            (
                &mut elsewhere,
                KeyCode::Char('u'),
                "u works on an environment",
            ),
            (&mut unmet, KeyCode::Char('g'), crate::actions::LAB_NODES),
        ];
        for (model, pressed, notice) in cases {
            let before = snapshot(model);

            assert_eq!(code(model, pressed), [], "{pressed:?}");

            assert_eq!(model.notice(), Some(notice), "{pressed:?}");
            assert_eq!(snapshot(model), before, "{pressed:?}");
        }
    }

    #[test]
    fn esc_left_and_h_close_the_action_menu_without_moving() {
        for closer in [KeyCode::Esc, KeyCode::Left, KeyCode::Char('h')] {
            let mut model = lab_devices_model();
            ch(&mut model, 'a');
            assert_eq!(model.menu(), Some(0));
            let before = (model.workbench(), model.focus(), model.tab());

            assert_eq!(code(&mut model, closer), []);

            assert_eq!(model.menu(), None, "{closer:?}");
            assert_eq!((model.workbench(), model.focus(), model.tab()), before);
        }
    }

    #[test]
    fn the_last_alert_leaving_after_enter_on_it_keeps_the_selected_device_and_the_open_box() {
        let mut model = devices_model(environment_located("infrahub"));
        model.apply(srl1_alerts(1));
        ch(&mut model, 'j');
        ch(&mut model, 'j');
        code(&mut model, KeyCode::Enter);
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Timeline));
        assert_eq!(model.selected_device().unwrap().name, "srl1");
        code(&mut model, KeyCode::Enter);
        let entry = model.popup_entry().cloned();
        assert!(entry.is_some());

        let commands = model.apply(Update::Alerts(Ok(Vec::new())));

        assert_eq!(commands, []);
        assert_eq!(model.popup_entry().cloned(), entry);
        assert_eq!(model.selected_device().unwrap().name, "srl1");
        assert_eq!(model.cursor(), Cursor::Device(0));
    }

    #[test]
    fn nodes_arrive_and_a_failure_goes_to_the_error_row_and_keeps_them() {
        let mut model = book_model();
        let at = Instant::now();
        model.tick(at, UNIX_EPOCH, (80, 24));
        let rows = vec![book::NodeRow {
            name: "srl1".to_string(),
            kind: "nokia_srlinux".to_string(),
            state: Some("running".to_string()),
        }];

        model.apply(Update::Nodes(Ok(rows.clone())));
        assert_eq!(model.nodes(), rows);

        model.apply(Update::Nodes(Err("docker is gone".to_string())));
        assert_eq!(model.error(), Some(("nodes", "docker is gone", at)));
        assert_eq!(model.nodes(), rows);
        model.apply(Update::Nodes(Ok(rows)));
        assert_eq!(model.error(), None);
    }

    const CONFIG_LINES: [&str; 2] = [
        "set / acl acl-filter cpm type ipv4 statistics-per-entry true",
        "set / acl acl-filter cpm type ipv4 entry 10 match ipv4 protocol icmp",
    ];
    const FAILED_GETS: [&str; 3] = [
        "nobs: ssh srl1: authentication failed",
        "nobs: ssh ceos1: no driver for the kind ceos yet",
        "nobs: ssh srl1: set NETWORK_AGENT_USER and NETWORK_AGENT_PASSWORD in the environment's .env file or in the shell",
    ];
    const FIRST_FETCH: &str = "13:40:51";

    fn at_clock(model: &mut Model, text: &str) {
        let seconds = text
            .split(':')
            .fold(0, |total, part| total * 60 + part.parse::<u64>().unwrap());
        model.tick(
            Instant::now(),
            UNIX_EPOCH + Duration::from_secs(seconds),
            (100, 30),
        );
    }

    fn answered(model: &mut Model, lines: &[&str], end: End) {
        for line in lines {
            model.apply(Update::ActionLine(line.to_string()));
        }
        model.apply(Update::ActionEnded(end));
    }

    fn fetched(model: &mut Model, lines: &[&str], clock: &str) {
        at_clock(model, clock);
        ch(model, 'g');
        answered(model, lines, End::Exited(0));
    }

    fn kept(lines: &[&str], fetched: &str) -> Option<Config> {
        Some(Config {
            lines: lines.iter().map(ToString::to_string).collect(),
            fetched: fetched.to_string(),
        })
    }

    #[test]
    fn g_in_a_lab_with_nodes_runs_device_fetch_of_the_selected_device() {
        let lab = book_dir();
        let mut model = lab_devices_model();

        let commands = ch(&mut model, 'g');

        assert_eq!(
            commands,
            [
                nobs(&["--environment", &lab, "device", "fetch", "nobs-t-srl1"]),
                Command::OpenTab(Tab::Config)
            ]
        );
        assert_eq!(model.question(), None);
        assert_eq!(model.run().unwrap().words, "device fetch nobs-t-srl1");
        answered(&mut model, &[], End::Exited(0));
        ch(&mut model, 'j');
        assert_eq!(
            ch(&mut model, 'g'),
            [
                nobs(&["--environment", &lab, "device", "fetch", "nobs-t-srl2"]),
                Command::OpenTab(Tab::Config)
            ]
        );
    }

    #[test]
    fn g_in_a_project_lab_runs_device_fetch_of_the_selected_device() {
        let lab = fixture("project-two-node").to_string_lossy().into_owned();
        let mut model = lab_model("project-two-node", "project-two-node/expected/lab_vars.yml");
        assert!(matches!(model.located().unwrap().kind, Kind::LabcliLab));

        assert_eq!(
            ch(&mut model, 'g'),
            [
                nobs(&["--environment", &lab, "device", "fetch", "nobs-t-srl1"]),
                Command::OpenTab(Tab::Config)
            ]
        );
    }

    #[test]
    fn a_failed_get_shows_the_command_line_word_for_word_and_exit_1() {
        for line in FAILED_GETS {
            let mut model = lab_devices_model();
            fetched(&mut model, &CONFIG_LINES, FIRST_FETCH);
            at_clock(&mut model, "13:45:00");

            ch(&mut model, 'g');
            model.apply(Update::ActionError(line.to_string()));
            model.apply(Update::ActionEnded(End::Exited(1)));

            let run = model.run().unwrap();
            assert_eq!(run.lines, [line]);
            assert_eq!(run.state, RunState::Ended(End::Exited(1)));
            assert_eq!(
                model.config_of("nobs-t-srl1").cloned(),
                kept(&CONFIG_LINES, FIRST_FETCH)
            );
        }
    }

    #[test]
    fn with_a_run_going_g_and_s_give_the_one_action_notice_and_open_nothing() {
        let mut model = lab_devices_model();
        ch(&mut model, 'g');
        code(&mut model, KeyCode::Enter);
        assert_eq!(model.tab(), Tab::Config);
        typed(&mut model, "[[");
        assert_eq!(model.tab(), Tab::Overview);

        assert_eq!(ch(&mut model, 'g'), []);

        assert_eq!(
            model.notice(),
            Some("one action at a time: device fetch nobs-t-srl1 is running")
        );
        assert_eq!(model.tab(), Tab::Overview);
        assert_eq!(model.run().unwrap().words, "device fetch nobs-t-srl1");
        assert_eq!(ch(&mut model, 's'), []);
        assert_eq!(
            model.notice(),
            Some("one action at a time: device fetch nobs-t-srl1 is running")
        );
        assert_eq!(model.entry(), None);
        assert_eq!(model.run().unwrap().words, "device fetch nobs-t-srl1");

        for key in ['g', 's'] {
            let mut model = lab_devices_model();
            ch(&mut model, '2');
            running(&mut model);
            ch(&mut model, '1');
            assert_eq!(ch(&mut model, key), [], "{key}");
            assert_eq!(
                model.notice(),
                Some("one action at a time: a up is running"),
                "{key}"
            );
            assert_eq!(model.tab(), Tab::Overview, "{key}");
            assert_eq!(model.entry(), None, "{key}");
            assert_eq!(model.run().unwrap().words, "a up", "{key}");
        }
    }

    #[test]
    fn a_good_get_keeps_every_line_in_order_with_time_and_count() {
        let lines: Vec<String> = (0..2005)
            .map(|entry| {
                format!("set / acl acl-filter cpm type ipv4 entry {entry} match ipv4 protocol icmp")
            })
            .collect();
        let shown: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut model = lab_devices_model();

        fetched(&mut model, &shown, FIRST_FETCH);

        let config = model.config_of("nobs-t-srl1").unwrap();
        assert_eq!(config.lines.len(), 2005);
        assert_eq!(config.lines[0], lines[0]);
        assert!(config.lines == lines, "the lines are not in order");
        assert_eq!(config.fetched, FIRST_FETCH);
        assert_eq!(model.run().unwrap().lines.len(), LOG_LINES);
    }

    #[test]
    fn a_failed_or_stopped_get_leaves_the_tab_as_it_was() {
        for end in [
            End::Exited(1),
            End::Stopped,
            End::NotStopped { group: 4242 },
        ] {
            let mut model = lab_devices_model();
            at_clock(&mut model, FIRST_FETCH);
            ch(&mut model, 'g');
            answered(&mut model, &CONFIG_LINES[..1], end);
            assert_eq!(model.config_of("nobs-t-srl1"), None, "{end:?}");

            fetched(&mut model, &CONFIG_LINES, FIRST_FETCH);
            at_clock(&mut model, "13:45:00");
            ch(&mut model, 'g');
            answered(&mut model, &CONFIG_LINES[1..], end);

            assert_eq!(
                model.config_of("nobs-t-srl1").cloned(),
                kept(&CONFIG_LINES, FIRST_FETCH),
                "{end:?}"
            );
        }
    }

    #[test]
    fn error_text_never_reaches_the_tab() {
        let mut model = lab_devices_model();
        at_clock(&mut model, FIRST_FETCH);
        ch(&mut model, 'g');

        model.apply(Update::ActionLine(CONFIG_LINES[0].to_string()));
        model.apply(Update::ActionError(FAILED_GETS[0].to_string()));
        model.apply(Update::ActionLine(CONFIG_LINES[1].to_string()));
        model.apply(Update::ActionEnded(End::Exited(0)));

        assert_eq!(
            model.config_of("nobs-t-srl1").cloned(),
            kept(&CONFIG_LINES, FIRST_FETCH)
        );
        assert_eq!(
            model.run().unwrap().lines,
            [CONFIG_LINES[0], FAILED_GETS[0], CONFIG_LINES[1]]
        );
    }

    #[test]
    fn an_answer_lands_on_the_device_it_was_asked_from() {
        let mut model = lab_devices_model();
        at_clock(&mut model, FIRST_FETCH);
        ch(&mut model, 'g');

        ch(&mut model, 'j');
        assert_eq!(model.selected_device().unwrap().name, "nobs-t-srl2");
        answered(&mut model, &CONFIG_LINES, End::Exited(0));

        assert_eq!(
            model.config_of("nobs-t-srl1").cloned(),
            kept(&CONFIG_LINES, FIRST_FETCH)
        );
        assert_eq!(model.config_of("nobs-t-srl2"), None);
    }

    #[test]
    fn two_devices_keep_their_own_configuration() {
        let mut model = lab_devices_model();
        fetched(&mut model, &CONFIG_LINES[..1], FIRST_FETCH);
        ch(&mut model, 'j');
        fetched(&mut model, &CONFIG_LINES[1..], "13:42:07");
        ch(&mut model, 'k');

        assert_eq!(
            model.config_of("nobs-t-srl1").cloned(),
            kept(&CONFIG_LINES[..1], FIRST_FETCH)
        );
        assert_eq!(
            model.config_of("nobs-t-srl2").cloned(),
            kept(&CONFIG_LINES[1..], "13:42:07")
        );
    }

    #[test]
    fn in_an_environment_g_and_s_do_nothing_and_are_not_shown() {
        let source = environment_source();
        let mut no_lab = Model::new(Start {
            source: Some(source.clone()),
            home: Workbench::Devices,
            chooser: false,
            ..start(vec![stack("a", &[])])
        });
        no_lab.apply(Update::Devices(Ok(source.devices().unwrap())));
        let mut no_device = lab_devices_model();
        no_device.apply(Update::Devices(Ok(Vec::new())));
        let models = [
            (
                "environment",
                devices_model(environment_located("infrahub")),
            ),
            ("no lab", no_lab),
            ("no device", no_device),
        ];
        for (name, mut model) in models {
            for (key, hint) in [('g', "g fetch"), ('s', "s run")] {
                let tab = model.tab();

                assert_eq!(ch(&mut model, key), [], "{name} {key}");

                assert!(model.run().is_none(), "{name} {key}");
                assert_eq!(model.question(), None, "{name} {key}");
                assert_eq!(model.entry(), None, "{name} {key}");
                let need = if name == "no device" {
                    format!("{key} works on a device")
                } else {
                    crate::actions::LAB_NODES.to_string()
                };
                assert_eq!(model.notice(), Some(need.as_str()), "{name} {key}");
                assert_eq!(model.tab(), tab, "{name} {key}");
                let line = key_line(&model, 200).concat();
                assert!(!line.contains(hint), "{name}: {line}");
                if name != "no device" {
                    let entries = help_entries(&model);
                    assert!(
                        entries.iter().all(|(seen, _)| *seen != key.to_string()),
                        "{name}: {entries:?}"
                    );
                }
            }
        }
        let lab = lab_devices_model();
        assert!(ready_in_menu(&lab, 'g') && ready_in_menu(&lab, 's'));

        let mut busy = devices_model(environment_located("infrahub"));
        ch(&mut busy, 'm');
        ch(&mut busy, 'y');
        let words = busy.run().unwrap().words.clone();
        for key in ['g', 's'] {
            assert_eq!(ch(&mut busy, key), [], "run going {key}");
            assert_eq!(
                busy.notice(),
                Some(crate::actions::LAB_NODES),
                "run going {key}"
            );
            assert_eq!(busy.entry(), None, "run going {key}");
            assert_eq!(busy.run().unwrap().words, words, "run going {key}");
        }
    }

    #[test]
    fn in_a_book_lab_m_with_a_run_going_says_it_needs_an_environment_and_starts_nothing() {
        let mut model = lab_devices_model();
        ch(&mut model, 'g');

        assert_eq!(ch(&mut model, 'm'), []);

        assert_eq!(model.notice(), Some(crate::actions::ENVIRONMENT));
        assert_eq!(model.question(), None);
        assert_eq!(model.run().unwrap().words, "device fetch nobs-t-srl1");
    }

    #[test]
    fn g_opens_the_config_tab_and_a_refused_g_does_not() {
        let mut model = lab_devices_model();
        assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Overview));

        let commands = ch(&mut model, 'g');

        assert_eq!(commands.last(), Some(&Command::OpenTab(Tab::Config)));
        assert_eq!((model.focus(), model.tab()), (Focus::List, Tab::Config));
        assert!(model.run_pane());

        code(&mut model, KeyCode::Enter);
        assert_eq!(model.tab(), Tab::Config);
        typed(&mut model, "[[");
        assert_eq!(model.tab(), Tab::Overview);
        assert_eq!(ch(&mut model, 'g'), []);
        assert_eq!(model.tab(), Tab::Overview);

        answered(&mut model, &CONFIG_LINES, End::Exited(0));
        for expected in [Tab::Interfaces, Tab::Config, Tab::Timeline] {
            assert_eq!(
                ch(&mut model, ']').last(),
                Some(&Command::OpenTab(expected))
            );
        }
    }

    fn entries(count: usize) -> Vec<String> {
        (1..=count)
            .map(|entry| {
                format!(
                    "set / acl acl-filter cpm type ipv4 entry {} match ipv4 protocol icmp",
                    entry * 10
                )
            })
            .collect()
    }

    fn on_config(lines: &[String]) -> Model {
        let mut model = lab_devices_model();
        let shown: Vec<&str> = lines.iter().map(String::as_str).collect();
        fetched(&mut model, &shown, FIRST_FETCH);
        code(&mut model, KeyCode::Enter);
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Config));
        model
    }

    fn scroll(model: &Model) -> usize {
        model.config().unwrap().3
    }

    #[test]
    fn the_config_pane_moves_filters_and_counts_hidden_lines() {
        let lines = entries(40);
        let mut model = on_config(&lines);

        ch(&mut model, 'k');
        assert_eq!(scroll(&model), 0);
        ch(&mut model, 'j');
        code(&mut model, KeyCode::Down);
        assert_eq!(scroll(&model), 2);
        code(&mut model, KeyCode::Up);
        assert_eq!(scroll(&model), 1);
        for _ in 0..50 {
            ch(&mut model, 'j');
        }
        assert_eq!(scroll(&model), 39);

        ch(&mut model, '/');
        assert!(model.typing());
        typed(&mut model, "entry 1");
        assert_eq!(model.typed_filter(), Some("entry 1"));
        code(&mut model, KeyCode::Enter);
        assert!(!model.typing());
        let (device, kept, shown, _) = model.config().unwrap();
        assert_eq!(device, "nobs-t-srl1");
        assert_eq!(kept.unwrap().lines.len(), 40);
        let wanted: Vec<&str> = lines
            .iter()
            .map(String::as_str)
            .filter(|line| line.contains("entry 1"))
            .collect();
        assert_eq!(shown, wanted);
        assert_eq!(shown.len(), 11);
        ch(&mut model, 'j');
        assert_eq!(scroll(&model), 10);
    }

    #[test]
    fn q_while_the_config_filter_types_is_text_and_does_not_quit() {
        let mut model = on_config(&entries(3));
        ch(&mut model, '/');

        assert_eq!(ch(&mut model, 'q'), []);

        assert!(!model.quit());
        assert_eq!(model.typed_filter(), Some("q"));
    }

    #[test]
    fn help_names_g_s_and_big_g_in_a_lab_with_nodes_and_m_only_in_an_environment() {
        let named = |model: &Model, key: &str| {
            help_entries(model)
                .iter()
                .filter(|(keys, _)| keys == key)
                .map(|(_, meaning)| *meaning)
                .collect::<Vec<_>>()
        };
        let lab = lab_devices_model();
        assert_eq!(named(&lab, "g"), ["fetch"]);
        assert_eq!(named(&lab, "s"), ["run"]);
        assert_eq!(named(&lab, "G"), ["check all"]);
        assert_eq!(named(&lab, "m"), Vec::<&str>::new());

        let environment = devices_model(environment_located("infrahub"));
        assert_eq!(named(&environment, "g"), Vec::<&str>::new());
        assert_eq!(named(&environment, "s"), Vec::<&str>::new());
        assert_eq!(named(&environment, "G"), Vec::<&str>::new());
        assert_eq!(named(&environment, "m"), ["maintenance"]);
    }

    #[test]
    fn the_config_scroll_goes_back_to_the_top_on_another_device() {
        let mut model = on_config(&entries(10));
        ch(&mut model, 'j');
        assert_eq!(scroll(&model), 1);

        code(&mut model, KeyCode::Esc);
        code(&mut model, KeyCode::Esc);
        assert_eq!(model.focus(), Focus::List);
        ch(&mut model, 'j');

        assert_eq!(model.config().unwrap().0, "nobs-t-srl2");
        assert_eq!(scroll(&model), 0);
    }

    const WANTED: [&str; 4] = [
        "set / interface ethernet-1/1 admin-state enable",
        "set / interface ethernet-1/1 mtu 9000",
        "set / interface ethernet-1/2 admin-state enable",
        "set / interface ethernet-1/2 mtu 9000",
    ];
    const ON_DEVICE: [&str; 4] = [
        "set / interface ethernet-1/1 admin-state enable",
        "set / interface ethernet-1/1 mtu 1500",
        "set / interface ethernet-1/2 admin-state enable",
        "set / system name host-name nobs-t-srl1",
    ];

    fn intended_of(texts: &[(&str, Result<&[&str], Failure>)]) -> Update {
        Update::Intended(
            texts
                .iter()
                .map(|(name, text)| {
                    let text = text.clone().map(|lines| lines.join("\n") + "\n");
                    (name.to_string(), text, Some(Syntax::SrLinux))
                })
                .collect(),
        )
    }

    fn on_intended(text: Result<&[&str], Failure>) -> Model {
        let mut model = lab_devices_model();
        at_clock(&mut model, "13:45:02");
        model.apply(intended_of(&[("nobs-t-srl1", text)]));
        code(&mut model, KeyCode::Enter);
        ch(&mut model, ']');
        ch(&mut model, ']');
        assert_eq!((model.focus(), model.tab()), (Focus::Tabs, Tab::Config));
        model
    }

    fn rows(model: &Model) -> Vec<(char, &str)> {
        model.intended_view().unwrap().rows
    }

    #[test]
    fn the_tab_opens_on_the_intended_view_with_no_mark_and_no_count_before_a_g() {
        let model = on_intended(Ok(&WANTED));

        let view = model.intended_view().unwrap();

        assert_eq!(view.since, "13:45:02");
        assert_eq!(view.lines, 4);
        assert_eq!((view.fetched, view.missing, view.error), (None, None, None));
        assert_eq!(view.rows, WANTED.map(|line| (' ', line)));
    }

    #[test]
    fn a_good_g_brings_the_marks_and_counts_only_the_plus_lines() {
        let mut model = on_intended(Ok(&WANTED));

        fetched(&mut model, &ON_DEVICE, "13:45:08");

        let view = model.intended_view().unwrap();
        assert_eq!((view.fetched, view.missing), (Some("13:45:08"), Some(2)));
        assert_eq!(
            view.rows,
            [
                (' ', WANTED[0]),
                ('+', WANTED[1]),
                ('-', ON_DEVICE[1]),
                (' ', WANTED[2]),
                ('+', WANTED[3]),
            ]
        );
    }

    #[test]
    fn the_marks_follow_a_changed_intended_text_with_no_g() {
        let mut model = on_intended(Ok(&WANTED));
        fetched(&mut model, &ON_DEVICE, "13:45:08");
        at_clock(&mut model, "13:46:00");

        let commands = model.apply(intended_of(&[(
            "nobs-t-srl1",
            Ok(&[WANTED[0], ON_DEVICE[1]]),
        )]));

        assert_eq!(commands, []);
        let view = model.intended_view().unwrap();
        assert_eq!(view.since, "13:46:00");
        assert_eq!((view.fetched, view.missing), (Some("13:45:08"), Some(0)));
        assert_eq!(view.rows, [(' ', WANTED[0]), (' ', ON_DEVICE[1])]);
    }

    #[test]
    fn the_intended_time_moves_only_when_the_text_changes() {
        let mut model = on_intended(Ok(&WANTED));
        at_clock(&mut model, "13:46:00");

        model.apply(intended_of(&[("nobs-t-srl1", Ok(&WANTED))]));

        assert_eq!(model.intended_view().unwrap().since, "13:45:02");
    }

    #[test]
    fn a_failed_g_keeps_the_marks_of_the_last_good_fetch_and_gives_its_error_words() {
        let mut model = on_intended(Ok(&WANTED));
        fetched(&mut model, &ON_DEVICE, "13:45:08");
        let before = format!("{:?}", model.intended_view());
        at_clock(&mut model, "13:47:00");

        ch(&mut model, 'g');
        answered(&mut model, &[&refusal()], End::Exited(1));

        assert_eq!(format!("{:?}", model.intended_view()), before);
        assert_eq!(
            model.fetch_error("nobs-t-srl1"),
            Some("authentication failed")
        );
    }

    #[test]
    fn a_failed_g_with_no_line_gives_its_exit_code_as_the_error_words() {
        let mut model = on_intended(Ok(&WANTED));

        ch(&mut model, 'g');
        answered(&mut model, &[], End::Exited(3));

        assert_eq!(model.fetch_error("nobs-t-srl1"), Some("exit 3"));
    }

    #[test]
    fn a_failed_g_whose_last_line_is_a_configuration_line_gives_the_exit_code_words() {
        let mut model = on_intended(Ok(&WANTED));

        ch(&mut model, 'g');
        answered(&mut model, &ON_DEVICE, End::Exited(1));

        assert_eq!(
            model.fetch_error("nobs-t-srl1"),
            Some("the device ended with exit code 1")
        );
    }

    const CEOS: &str = "nobs-t-ceos1";
    const NO_DRIVER: &str = "no driver for the kind ceos yet";

    fn owned(lines: &[&str]) -> Vec<String> {
        lines.iter().map(ToString::to_string).collect()
    }

    fn agreement_after(lines: &[&str]) -> (Agreement, Option<usize>) {
        let mut model = on_intended(Ok(&WANTED));
        fetched(&mut model, lines, "13:45:08");
        let header = model.intended_view().unwrap().missing;
        (model.agreement(SRL1), header)
    }

    #[test]
    fn the_cell_is_the_header_count_for_none_one_and_several_missing() {
        let one = [WANTED[0], WANTED[1], WANTED[2]];

        assert_eq!(agreement_after(&WANTED), (Agreement::InSync, Some(0)));
        assert_eq!(agreement_after(&one), (Agreement::Missing(1), Some(1)));
        assert_eq!(
            agreement_after(&ON_DEVICE),
            (Agreement::Missing(2), Some(2))
        );
        assert_eq!(agreement_after(&[]), (Agreement::Missing(4), Some(4)));
    }

    #[test]
    fn the_cell_the_count_and_the_marks_read_a_line_as_the_device_reads_it() {
        let typed = [
            "set / interface \"ethernet-1/1\" admin-state enable",
            "set / interface ethernet-1/1 description 'to spine'",
        ];
        let printed = [
            "set / interface ethernet-1/1 admin-state enable",
            "set / interface ethernet-1/1 description \"to spine\"",
        ];
        let mut model = on_intended(Ok(&typed));
        fetched(&mut model, &printed, "13:45:08");
        assert_eq!(model.agreement(SRL1), Agreement::InSync);
        assert_eq!(model.intended_view().unwrap().missing, Some(0));
        assert_eq!(rows(&model), typed.map(|line| (' ', line)));

        let changed = [
            printed[0],
            "set / interface ethernet-1/1 description uplink",
        ];
        fetched(&mut model, &changed, "13:46:00");
        assert_eq!(model.agreement(SRL1), Agreement::Missing(1));
        assert_eq!(model.intended_view().unwrap().missing, Some(1));
        assert_eq!(
            rows(&model),
            [(' ', typed[0]), ('+', typed[1]), ('-', changed[1])]
        );
    }

    #[test]
    fn a_thousand_lacking_lines_are_counted_whole_by_the_cell_and_the_header() {
        let wanted: Vec<String> = (0..1000)
            .map(|line| format!("set / nobs-t-line {line} on"))
            .collect();
        let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
        let mut model = on_intended(Ok(&wanted));

        fetched(&mut model, &[], "13:45:08");

        assert_eq!(model.agreement(SRL1), Agreement::Missing(1000));
        assert_eq!(model.intended_view().unwrap().missing, Some(1000));
    }

    #[test]
    fn the_cell_is_unknown_before_a_fetch_and_with_no_intended_text() {
        let mut unread = lab_devices_model();
        assert_eq!(unread.agreement(SRL1), Agreement::Unknown);
        fetched(&mut unread, &WANTED, "13:45:08");
        assert_eq!(unread.agreement(SRL1), Agreement::Unknown);

        assert_eq!(on_intended(Ok(&WANTED)).agreement(SRL1), Agreement::Unknown);

        let failures = [
            Failure::NoTemplate("no template for kind nokia_srlinux".to_string()),
            Failure::Other("templates/srl.j2: undefined value".to_string()),
        ];
        for failure in failures {
            let mut model = on_intended(Err(failure.clone()));
            fetched(&mut model, &WANTED, "13:45:08");
            assert_eq!(model.agreement(SRL1), Agreement::Unknown, "{failure:?}");
        }
    }

    #[test]
    fn the_cell_follows_a_changed_intended_text_with_no_fetch() {
        let mut model = on_intended(Ok(&WANTED));
        fetched(&mut model, &ON_DEVICE, "13:45:08");
        assert_eq!(model.agreement(SRL1), Agreement::Missing(2));

        model.apply(intended_of(&[(SRL1, Ok(&[WANTED[0], ON_DEVICE[1]]))]));
        assert_eq!(model.agreement(SRL1), Agreement::InSync);

        model.apply(intended_of(&[(SRL1, Err(Failure::Other("x".to_string())))]));
        assert_eq!(model.agreement(SRL1), Agreement::Unknown);
    }

    #[test]
    fn a_failed_g_shows_failed_also_with_no_template_and_a_good_g_clears_it() {
        let mut model = on_intended(Ok(&WANTED));
        fetched(&mut model, &WANTED, "13:45:08");
        ch(&mut model, 'g');
        answered(&mut model, &[&refusal()], End::Exited(1));
        assert_eq!(model.agreement(SRL1), Agreement::Failed);

        fetched(&mut model, &WANTED, "13:46:00");
        assert_eq!(model.agreement(SRL1), Agreement::InSync);
        assert_eq!(model.fetch_error(SRL1), None);

        let no_template = Failure::NoTemplate("no template for kind nokia_srlinux".to_string());
        let mut bare = on_intended(Err(no_template));
        ch(&mut bare, 'g');
        answered(&mut bare, &[&refusal()], End::Exited(1));
        assert_eq!(bare.agreement(SRL1), Agreement::Failed);
    }

    #[test]
    fn a_failed_g_or_check_shows_failed_and_a_good_check_clears_it() {
        for by_check in [false, true] {
            let mut model = on_intended(Ok(&WANTED));
            fetched(&mut model, &ON_DEVICE, "13:45:08");
            if by_check {
                checked_run(
                    &mut model,
                    End::Exited(1),
                    vec![(SRL1, Err(NO_DRIVER.to_string()))],
                );
            } else {
                ch(&mut model, 'g');
                answered(&mut model, &[&refusal()], End::Exited(1));
            }
            assert_eq!(model.agreement(SRL1), Agreement::Failed, "{by_check}");

            checked_run(&mut model, End::Exited(0), vec![(SRL1, Ok(owned(&WANTED)))]);

            assert_eq!(model.agreement(SRL1), Agreement::InSync, "{by_check}");
            assert_eq!(model.fetch_error(SRL1), None, "{by_check}");
        }
    }

    #[test]
    fn a_good_check_entry_clears_the_marker_of_its_device_only() {
        let srl1 = Target::Device(SRL1.to_string());
        let srl2 = Target::Device("nobs-t-srl2".to_string());
        let mut model = lab_devices_model();
        ch(&mut model, 'g');
        answered(&mut model, &[&refusal()], End::Exited(1));
        ch(&mut model, 'j');
        ch(&mut model, 'g');
        answered(&mut model, &["x"], End::Exited(1));
        assert!(model.failed(&srl1) && model.failed(&srl2));

        checked_run(&mut model, End::Exited(1), vec![(SRL1, Ok(owned(&WANTED)))]);

        assert!(!model.failed(&srl1));
        assert!(model.failed(&srl2));
        assert!(model.failed(&Target::Lab));

        let mut fresh = lab_devices_model();
        checked_run(
            &mut fresh,
            End::Exited(1),
            vec![(SRL1, Err(NO_DRIVER.to_string()))],
        );
        assert!(!fresh.failed(&srl1));
    }

    #[test]
    fn a_stopped_g_or_check_marks_no_device_and_keeps_every_cell() {
        let mut model = on_intended(Ok(&WANTED));
        fetched(&mut model, &ON_DEVICE, "13:45:08");

        for end in [End::Stopped, End::NotStopped { group: 7 }] {
            ch(&mut model, 'g');
            answered(&mut model, &[&refusal()], end);
            assert_eq!(model.agreement(SRL1), Agreement::Missing(2), "{end:?}");
            assert_eq!(model.fetch_error(SRL1), None, "{end:?}");

            ch(&mut model, 'G');
            model.apply(Update::ActionEnded(end));
            assert_eq!(model.agreement(SRL1), Agreement::Missing(2), "{end:?}");
        }
    }

    #[test]
    fn every_cell_keeps_its_value_while_a_check_runs() {
        let mut model = on_intended(Ok(&WANTED));
        fetched(&mut model, &ON_DEVICE, "13:45:08");

        let commands = ch(&mut model, 'G');
        model.apply(Update::ActionLine("nobs-t-srl1  in sync".to_string()));

        assert!(
            matches!(&commands[..], [Command::Run { .. }]),
            "{commands:?}"
        );
        let run = model.run().unwrap();
        assert_eq!(
            (run.words.as_str(), run.state),
            ("device check", RunState::Running)
        );
        assert_eq!(model.agreement(SRL1), Agreement::Missing(2));
    }

    fn checked_run(model: &mut Model, end: End, entries: Vec<(&str, Result<Vec<String>, String>)>) {
        ch(model, 'G');
        assert_eq!(
            model.apply(Update::ActionEnded(end)),
            [Command::Collect(check_folder())]
        );
        let entries = entries
            .into_iter()
            .map(|(name, fetched)| (name.to_string(), fetched))
            .collect();
        model.apply(Update::Checked(entries));
    }

    #[test]
    fn a_check_fills_each_device_it_names_at_the_clock_and_leaves_every_other_as_it_was() {
        let mut model = lab_devices_model();
        let wanted = [SRL1, "nobs-t-srl2", CEOS].map(|name| (name, Ok(&WANTED[..])));
        model.apply(intended_of(&wanted));
        at_clock(&mut model, "13:45:08");
        checked_run(
            &mut model,
            End::Exited(1),
            vec![(SRL1, Ok(owned(&ON_DEVICE)))],
        );
        at_clock(&mut model, "13:50:00");

        checked_run(
            &mut model,
            End::Exited(1),
            vec![
                ("nobs-t-srl2", Ok(owned(&WANTED[..3]))),
                (CEOS, Err(NO_DRIVER.to_string())),
            ],
        );

        assert_eq!(model.agreement(SRL1), Agreement::Missing(2));
        assert_eq!(model.config_of(SRL1), kept(&ON_DEVICE, "13:45:08").as_ref());
        assert_eq!(model.fetch_error(SRL1), None);
        assert_eq!(model.agreement("nobs-t-srl2"), Agreement::Missing(1));
        assert_eq!(
            model.config_of("nobs-t-srl2"),
            kept(&WANTED[..3], "13:50:00").as_ref()
        );
        assert_eq!(model.agreement(CEOS), Agreement::Failed);
        assert_eq!(model.fetch_error(CEOS), Some(NO_DRIVER));

        ch(&mut model, 'j');
        let view = model.intended_view().unwrap();
        assert_eq!(model.config().unwrap().0, "nobs-t-srl2");
        assert_eq!((view.fetched, view.missing), (Some("13:50:00"), Some(1)));
        assert_eq!(view.rows.last(), Some(&('+', WANTED[3])));
    }

    #[test]
    fn a_typed_login_is_kept_for_a_check_and_forgotten_only_when_a_device_refuses_it() {
        let typed = || {
            let mut model = asking(None, None);
            assert_eq!(ch(&mut model, 'G'), []);
            entered(&mut model, USER);
            let commands = entered(&mut model, SECRET);
            assert!(
                matches!(&commands[..], [Command::Run { login: given, .. }] if *given == login(Some(USER), Some(SECRET))),
                "{commands:?}"
            );
            model
        };
        let mut refused = typed();
        let mut down = typed();

        checked_run(
            &mut refused,
            End::Exited(1),
            vec![
                (SRL1, Ok(owned(&WANTED))),
                (
                    "nobs-t-srl2",
                    Err(device::Error::AuthenticationFailed.to_string()),
                ),
            ],
        );
        checked_run(
            &mut down,
            End::Exited(1),
            vec![("nobs-t-srl2", Err(NO_DRIVER.to_string()))],
        );

        assert_eq!(ch(&mut refused, 'G'), []);
        assert_eq!(key_line(&refused, 100), [USER_STEP]);
        let again = ch(&mut down, 'G');
        assert!(
            matches!(&again[..], [Command::Run { login: given, .. }] if *given == login(Some(USER), Some(SECRET))),
            "{again:?}"
        );
    }

    #[test]
    fn g_big_runs_the_check_with_the_private_folder_and_every_end_of_it_collects_the_folder() {
        let lab = book_dir();
        let folder = check_folder();
        let save = folder.to_string_lossy().into_owned();
        let ends = [
            End::Exited(0),
            End::Exited(1),
            End::Stopped,
            End::NotStopped { group: 7 },
        ];
        for end in ends {
            let mut model = lab_devices_model();
            let commands = ch(&mut model, 'G');
            assert_eq!(
                commands,
                [nobs(&[
                    "--environment",
                    &lab,
                    "device",
                    "check",
                    "--save",
                    &save
                ])]
            );
            assert_eq!(model.run().unwrap().words, "device check");
            let ended = model.apply(Update::ActionEnded(end));
            assert_eq!(ended, [Command::Collect(folder.clone())], "{end:?}");
        }
        let mut fetching = lab_devices_model();
        ch(&mut fetching, 'g');
        assert_eq!(fetching.apply(Update::ActionEnded(End::Exited(0))), []);
        assert_eq!(folder.parent(), Some(std::env::temp_dir().as_path()));
        assert_eq!(
            folder.file_name().unwrap().to_string_lossy(),
            format!("nobs-check-{}", std::process::id())
        );
    }

    const OTHER: [&str; 2] = [
        "set / system information location nobs-t-x",
        "set / system information contact nobs-t-y",
    ];

    fn with_intended(mut model: Model) -> Model {
        model.apply(intended_of(&[(SRL1, Ok(&WANTED)), (SRL2, Ok(&OTHER))]));
        model
    }

    fn push_args(device: &str) -> Vec<OsString> {
        let save = check_folder().to_string_lossy().into_owned();
        os(&[
            "--environment",
            &book_dir(),
            "device",
            "push",
            "--yes",
            device,
            "--save",
            &save,
        ])
    }

    fn push_run(device: &str, login: Login) -> Command {
        Command::Run {
            program: PathBuf::from("/bin/nobs"),
            args: push_args(device),
            login,
            allowed: granted(),
        }
    }

    fn asked_text(model: &Model) -> String {
        model.question().unwrap().text()
    }

    #[test]
    fn p_on_a_node_asks_a_yes_that_names_the_device_its_lines_and_what_is_missing() {
        let mut model = with_intended(lab_devices_model());

        assert_eq!(ch(&mut model, 'P'), []);
        assert!(model.run().is_none());
        assert_eq!(asked_text(&model), push_question(SRL1, "4 lines"));

        let cases: [(&[&str], End, &str); 3] = [
            (&ON_DEVICE, End::Exited(0), "4 lines, 2 missing"),
            (&WANTED, End::Exited(0), "4 lines, 0 missing"),
            (&[&refusal()], End::Exited(1), "4 lines, state not known"),
        ];
        for (lines, end, counts) in cases {
            let mut model = with_intended(lab_devices_model());
            ch(&mut model, 'g');
            answered(&mut model, lines, end);
            ch(&mut model, 'P');
            assert_eq!(asked_text(&model), push_question(SRL1, counts));
        }

        let mut one = lab_devices_model();
        one.apply(intended_of(&[(SRL1, Ok(&WANTED[..1]))]));
        ch(&mut one, 'P');
        assert_eq!(asked_text(&one), push_question(SRL1, "1 line"));
    }

    fn push_question(device: &str, counts: &str) -> String {
        format!(
            "Push the intended configuration ({counts}) to {device}, which changes its running configuration? y/n"
        )
    }

    #[test]
    fn p_on_the_second_device_asks_for_it_and_y_pushes_it() {
        let mut model = with_intended(lab_devices_model());
        ch(&mut model, 'j');

        ch(&mut model, 'P');

        assert_eq!(asked_text(&model), push_question(SRL2, "2 lines"));
        assert_eq!(ch(&mut model, 'y'), [push_run(SRL2, Login::default())]);
        assert_eq!(model.run().unwrap().words, "device push nobs-t-srl2");
    }

    #[test]
    fn y_runs_the_push_with_the_login_typed_before_it_or_asks_the_missing_login_after_it() {
        let typed = login(Some(USER), Some(SECRET));
        let mut before = with_intended(asking(None, None));
        logged_in(&mut before);
        answered(&mut before, &WANTED, End::Exited(0));
        assert_eq!(ch(&mut before, 'P'), []);
        assert!(before.question().is_some());

        assert_eq!(ch(&mut before, 'y'), [push_run(SRL1, typed.clone())]);

        let mut after = with_intended(asking(None, None));
        assert_eq!(ch(&mut after, 'P'), []);
        assert!(after.login_entry().is_none());
        assert!(after.question().is_some());
        assert_eq!(ch(&mut after, 'y'), []);
        assert_eq!(key_line(&after, 100), [USER_STEP]);
        assert_eq!(entered(&mut after, USER), []);
        assert_eq!(entered(&mut after, SECRET), [push_run(SRL1, typed)]);

        let mut found = with_intended(lab_devices_model());
        ch(&mut found, 'P');
        assert_eq!(ch(&mut found, 'y'), [push_run(SRL1, Login::default())]);
    }

    #[test]
    fn no_esc_and_every_other_key_than_y_push_nothing_and_ask_no_login() {
        let keys = [
            key(KeyCode::Char('n')),
            key(KeyCode::Esc),
            key(KeyCode::Enter),
            key(KeyCode::Char('Y')),
            key(KeyCode::Char('P')),
            key(KeyCode::Char('g')),
            key(KeyCode::Char('j')),
            KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('y'), KeyModifiers::ALT),
        ];
        for pressed in keys {
            let mut model = with_intended(asking(None, None));
            ch(&mut model, 'P');

            let commands = handle(&mut model, pressed);

            let reaches = commands
                .iter()
                .any(|command| matches!(command, Command::Run { .. } | Command::TermOpen { .. }));
            assert!(!reaches, "{pressed:?}: {commands:?}");
            assert!(model.run().is_none(), "{pressed:?}");
            assert_eq!(model.question(), None, "{pressed:?}");
            assert!(model.login_entry().is_none(), "{pressed:?}");
            assert_eq!(
                model.notice(),
                Some("not run: device push nobs-t-srl1"),
                "{pressed:?}"
            );
        }
    }

    #[test]
    fn no_update_answers_the_question_of_a_push() {
        let mut model = with_intended(lab_devices_model());
        ch(&mut model, 'P');
        let updates = [
            Update::ActionLine("nobs-t-srl1  in sync".to_string()),
            Update::ActionEnded(End::Exited(0)),
            Update::Checked(vec![(SRL1.to_string(), Ok(owned(&WANTED)))]),
            intended_of(&[(SRL1, Ok(&ON_DEVICE))]),
            Update::Devices(Ok(lab_vars_source("book-lab/containerlab/lab_vars.yml")
                .devices()
                .unwrap())),
            Update::Nodes(Ok(Vec::new())),
        ];
        for update in updates {
            let said = format!("{update:?}");
            let commands = model.apply(update);
            let reaches = commands
                .iter()
                .any(|command| matches!(command, Command::Run { .. } | Command::TermOpen { .. }));
            assert!(!reaches, "{said}: {commands:?}");
            assert!(model.run().is_none(), "{said}");
        }
        assert!(model.question().is_some());
    }

    const PORT: &str = "ethernet-1/1";
    const SECOND_PORT: &str = "ethernet-1/2";

    fn on_interfaces(mut model: Model) -> Model {
        model.apply(nodes(&[SRL1, SRL2]));
        code(&mut model, KeyCode::Enter);
        ch(&mut model, ']');
        model
    }

    fn book_devices(change: impl Fn(&mut Device)) -> Update {
        let mut devices = lab_vars_source("book-lab/containerlab/lab_vars.yml")
            .devices()
            .unwrap();
        devices.iter_mut().for_each(change);
        Update::Devices(Ok(devices))
    }

    fn flap_run(interface: &str, login: Login) -> Command {
        Command::Run {
            program: PathBuf::from("/bin/nobs"),
            args: os(&[
                "--environment",
                &book_dir(),
                "device",
                "flap",
                "--yes",
                SRL1,
                interface,
            ]),
            login,
            allowed: granted(),
        }
    }

    #[test]
    fn f_on_the_second_interface_asks_the_question_of_the_core_and_y_flaps_that_interface() {
        let mut model = lab_devices_model();
        model.apply(book_devices(|device| {
            let mut second = device.interfaces[0].clone();
            second.name = SECOND_PORT.to_string();
            device.interfaces.push(second);
        }));
        let mut model = on_interfaces(model);
        ch(&mut model, 'j');

        assert_eq!(ch(&mut model, 'F'), []);
        assert_eq!(code(&mut model, KeyCode::Enter), []);

        assert!(model.run().is_none());
        assert_eq!(
            asked_text(&model),
            format!("Flap {SECOND_PORT} on {SRL1}: down for 5 seconds, 1 time? y/n")
        );
        assert_eq!(
            ch(&mut model, 'y'),
            [flap_run(SECOND_PORT, Login::default())]
        );
        assert_eq!(
            model.run().unwrap().words,
            "device flap nobs-t-srl1 ethernet-1/2"
        );
    }

    #[test]
    fn f_on_an_interface_nobs_refuses_shows_its_line_at_once_and_asks_and_runs_nothing() {
        let cases = [
            (
                "mgmt0",
                "nobs: flap nobs-t-srl1: mgmt0 is the management interface",
            ),
            (
                "ethernet-1/1 x",
                "nobs: flap nobs-t-srl1: \"ethernet-1/1 x\" is not the name of one interface",
            ),
        ];
        for (interface, line) in cases {
            for (login, mut model) in [
                ("no login", asking(None, None)),
                ("login", lab_devices_model()),
            ] {
                model.apply(book_devices(|device| {
                    device.interfaces[0].name = interface.to_string();
                }));
                let mut model = on_interfaces(model);
                assert!(ready_in_menu(&model, 'F'), "{login}");

                assert_eq!(ch(&mut model, 'F'), [], "{interface} {login}");

                assert_eq!(model.question(), None, "{interface} {login}");
                assert!(model.login_entry().is_none(), "{interface} {login}");
                assert!(model.run().is_none(), "{interface} {login}");
                assert_eq!(model.notice(), Some(line), "{interface} {login}");
                let rows = key_line(&model, 60);
                let shown: Vec<&str> = rows.iter().map(|row| row.trim()).collect();
                assert_eq!(shown.join(" "), line, "{interface} {login}");
            }
        }
        for mut model in [
            on_interfaces(asking(None, None)),
            on_interfaces(lab_devices_model()),
        ] {
            assert_eq!(ch(&mut model, 'F'), []);
            assert_eq!(model.notice(), None);
            assert!(model.flap_form().is_some());
        }
    }

    #[test]
    fn the_device_menu_offers_the_table_actions_of_a_device_and_an_interface_and_flaps_in_the_simulator(
    ) {
        let mut model = devices_model(environment_located("infrahub"));
        let table: Vec<&str> = [On::Device, On::Interface]
            .iter()
            .flat_map(|on| {
                core_actions::ACTIONS
                    .iter()
                    .filter(move |entry| entry.on == *on)
            })
            .map(|entry| entry.name)
            .collect();
        let rows = model.menu_rows();
        let names: Vec<&str> = rows.iter().map(|(action, _)| action.name).collect();
        assert_eq!(names, table);
        let reason = |name: &str| {
            rows.iter()
                .find(|(action, _)| action.name == name)
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(reason("flap"), None);
        assert_eq!(reason("maintenance"), None);
        assert_eq!(reason("incident").as_deref(), Some("type nobs incident"));
        assert_eq!(reason("fetch").as_deref(), Some(crate::actions::LAB_NODES));
        assert!(ready_in_menu(&model, 'F'));
        ch(&mut model, '?');
        assert!(crate::screen::help_text(&model)
            .iter()
            .any(|line| line.contains("F flap")));
        code(&mut model, KeyCode::Esc);

        assert_eq!(ch(&mut model, 'F'), []);
        assert_eq!(model.flap_form().unwrap().interface(), "ethernet-1/1");
        code(&mut model, KeyCode::Right);
        code(&mut model, KeyCode::Tab);
        code(&mut model, KeyCode::Backspace);
        code(&mut model, KeyCode::Backspace);
        ch(&mut model, '9');
        let commands = code(&mut model, KeyCode::Enter);

        assert_eq!(model.question(), None);
        assert_eq!(
            commands,
            [Command::Run {
                program: PathBuf::from("/bin/nobs"),
                args: os(&[
                    "--environment",
                    &fixture("env-one").display().to_string(),
                    "flap-interface",
                    "--yes",
                    "-d",
                    "srl1",
                    "-i",
                    "ethernet-1/10",
                    "--up-duration",
                    "30s",
                    "--down-duration",
                    "9s",
                    "--duration",
                    "78s",
                ]),
                login: Login::default(),
                allowed: granted(),
            }]
        );

        let alerts = observability_model(Vec::new()).menu_rows();
        let shown: Vec<(&str, Option<&str>)> = alerts
            .iter()
            .map(|(action, reason)| (action.name, reason.as_deref()))
            .collect();
        assert_eq!(shown, [("silences", Some("type nobs silences"))]);
    }

    #[test]
    fn the_flap_form_in_the_simulator_always_sends_the_three_durations_of_what_it_shows() {
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, 'F');
        let fields: Vec<String> = model
            .flap_form()
            .unwrap()
            .fields()
            .iter()
            .map(|(text, _)| text.to_string())
            .collect();
        assert_eq!(fields, ["ethernet-1/1", "60", "2"]);
        let base = [
            "--environment".to_string(),
            fixture("env-one").display().to_string(),
            "flap-interface".to_string(),
            "--yes".to_string(),
            "-d".to_string(),
            "srl1".to_string(),
            "-i".to_string(),
            "ethernet-1/1".to_string(),
        ];
        let run = |duration: &str| {
            let flags = [
                "--up-duration",
                "30s",
                "--down-duration",
                "60s",
                "--duration",
                duration,
            ];
            Command::Run {
                program: PathBuf::from("/bin/nobs"),
                args: os(&base
                    .iter()
                    .map(String::as_str)
                    .chain(flags)
                    .collect::<Vec<_>>()),
                login: Login::default(),
                allowed: granted(),
            }
        };

        assert_eq!(code(&mut model, KeyCode::Enter), [run("180s")]);

        let mut changed = devices_model(environment_located("infrahub"));
        ch(&mut changed, 'F');
        code(&mut changed, KeyCode::Tab);
        code(&mut changed, KeyCode::Tab);
        code(&mut changed, KeyCode::Backspace);
        ch(&mut changed, '3');
        assert_eq!(code(&mut changed, KeyCode::Enter), [run("270s")]);
    }

    #[test]
    fn esc_in_the_flap_form_runs_nothing_and_a_flap_over_ssh_still_asks_after_the_form() {
        let mut model = devices_model(environment_located("infrahub"));
        ch(&mut model, 'F');
        assert_eq!(code(&mut model, KeyCode::Esc), []);
        assert!(model.flap_form().is_none() && model.question().is_none());
        assert_eq!(model.notice(), Some("not run: flap ethernet-1/1 on srl1"));

        let mut ssh = on_interfaces(lab_devices_model());
        ch(&mut ssh, 'F');
        ch(&mut ssh, '0');
        assert_eq!(code(&mut ssh, KeyCode::Enter), []);
        assert_eq!(
            asked_text(&ssh),
            format!("Flap {PORT} on {SRL1}: down for 50 seconds, 1 time? y/n")
        );
        assert!(ssh
            .question()
            .unwrap()
            .command()
            .unwrap()
            .ends_with(&format!("--delay{NO_BREAK}50")));
    }

    #[test]
    fn the_flap_word_says_a_form_where_its_enter_runs_and_asks_first_where_a_yes_follows() {
        let word = |model: &Model| {
            let rows = model.menu_rows();
            let (action, reason) = rows.iter().find(|(action, _)| action.key == 'F').unwrap();
            crate::actions::menu_word(action, reason.is_some(), model)
        };
        let mut simulated = devices_model(environment_located("infrahub"));
        assert_eq!(word(&simulated), "asks in a form");
        ch(&mut simulated, 'F');
        assert!(!code(&mut simulated, KeyCode::Enter).is_empty());
        assert!(simulated.question().is_none());

        let mut ssh = on_interfaces(lab_devices_model());
        assert_eq!(word(&ssh), "asks first");
        ch(&mut ssh, 'F');
        assert_eq!(code(&mut ssh, KeyCode::Enter), []);
        assert!(ssh.question().is_some());
    }

    fn flap_asked(model: &mut Model) {
        ch(model, 'F');
        code(model, KeyCode::Enter);
    }

    #[test]
    fn y_on_a_flap_asks_the_missing_login_and_then_flaps_with_it() {
        let typed = login(Some(USER), Some(SECRET));
        let mut model = on_interfaces(asking(None, None));

        assert_eq!(ch(&mut model, 'F'), []);
        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert!(model.login_entry().is_none());
        assert!(model.question().is_some());
        assert_eq!(ch(&mut model, 'y'), []);
        assert_eq!(key_line(&model, 100), [USER_STEP]);
        assert_eq!(entered(&mut model, USER), []);
        assert_eq!(entered(&mut model, SECRET), [flap_run(PORT, typed)]);

        let mut found = on_interfaces(lab_devices_model());
        flap_asked(&mut found);
        assert_eq!(ch(&mut found, 'y'), [flap_run(PORT, Login::default())]);
    }

    #[test]
    fn a_typed_login_the_device_refuses_at_f_is_forgotten_and_the_next_f_asks_again() {
        let typed = login(Some(USER), Some(SECRET));
        let mut model = on_interfaces(asking(None, None));
        flap_asked(&mut model);
        ch(&mut model, 'y');
        entered(&mut model, USER);
        assert_eq!(entered(&mut model, SECRET), [flap_run(PORT, typed)]);
        model.apply(Update::ActionError(refusal()));
        model.apply(Update::ActionEnded(End::Exited(1)));
        assert_eq!(model.run().unwrap().lines, [refusal()]);

        assert_eq!(ch(&mut model, 'F'), []);
        assert_eq!(code(&mut model, KeyCode::Enter), []);
        assert_eq!(ch(&mut model, 'y'), []);
        assert_eq!(key_line(&model, 100), [USER_STEP]);
    }

    #[test]
    fn a_failed_flap_marks_its_device_row_and_a_flap_that_ends_0_clears_it() {
        let srl1 = Target::Device(SRL1.to_string());
        let mut model = on_interfaces(lab_devices_model());
        flap_asked(&mut model);
        ch(&mut model, 'y');
        answered(&mut model, &["x"], End::Exited(4));

        assert!(model.failed(&srl1));

        flap_asked(&mut model);
        ch(&mut model, 'y');
        answered(&mut model, &[], End::Exited(0));

        assert!(!model.failed(&srl1));
    }

    #[test]
    fn no_esc_and_every_other_key_than_y_flap_nothing_and_ask_no_login() {
        let keys = [
            key(KeyCode::Char('n')),
            key(KeyCode::Esc),
            key(KeyCode::Enter),
            key(KeyCode::Char('Y')),
            key(KeyCode::Char('F')),
            key(KeyCode::Char('j')),
            KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('y'), KeyModifiers::ALT),
        ];
        for pressed in keys {
            let mut model = on_interfaces(asking(None, None));
            flap_asked(&mut model);

            let commands = handle(&mut model, pressed);

            let reaches = commands
                .iter()
                .any(|command| matches!(command, Command::Run { .. } | Command::TermOpen { .. }));
            assert!(!reaches, "{pressed:?}: {commands:?}");
            assert!(model.run().is_none(), "{pressed:?}");
            assert_eq!(model.question(), None, "{pressed:?}");
            assert!(model.login_entry().is_none(), "{pressed:?}");
            assert_eq!(
                model.notice(),
                Some("not run: device flap nobs-t-srl1 ethernet-1/1"),
                "{pressed:?}"
            );
        }
    }

    #[test]
    fn f_starts_nothing_without_an_interface_a_driver_or_a_lab_with_nodes_or_a_simulator() {
        let mut fitting = on_interfaces(lab_devices_model());
        assert!(ready_in_menu(&fitting, 'F'));
        ch(&mut fitting, 'F');
        assert!(fitting.flap_form().is_some());

        let mut no_row = lab_devices_model();
        no_row.apply(book_devices(|device| device.interfaces.clear()));
        let mut ceos = on_interfaces(lab_devices_model());
        ceos.apply(Update::Nodes(Ok(vec![book::NodeRow {
            name: SRL1.to_string(),
            kind: "ceos".to_string(),
            state: Some("running".to_string()),
        }])));
        let mut no_nodes = lab_devices_model();
        code(&mut no_nodes, KeyCode::Enter);
        ch(&mut no_nodes, ']');
        let mut environment = ssh_environment();
        code(&mut environment, KeyCode::Enter);
        ch(&mut environment, ']');
        let cases = [
            ("no row", on_interfaces(no_row)),
            ("ceos", ceos),
            ("no nodes", no_nodes),
            ("environment over ssh without nodes", environment),
        ];

        for (name, mut model) in cases {
            assert!(!key_line(&model, 200).concat().contains("F flap"), "{name}");
            assert!(!ready_in_menu(&model, 'F'), "{name}");
            assert_eq!(ch(&mut model, 'F'), [], "{name}");
            assert_eq!(model.question(), None, "{name}");
            assert!(model.run().is_none(), "{name}");
            assert!(model.login_entry().is_none(), "{name}");
        }
    }

    const PEER: Option<&str> = Some("peer");
    const LOOPBACK: Option<&str> = Some("loopback");
    const NO_LOOPBACK: &str = "flap is not offered on a loopback interface";

    fn simulated_and_ssh(interfaces: &[(&str, Option<&str>)]) -> [(&'static str, Model); 2] {
        [
            ("simulated", devices_model(environment_located("infrahub"))),
            ("ssh", lab_devices_model()),
        ]
        .map(|(way, mut model)| {
            let mut devices = model.devices().to_vec();
            for device in &mut devices {
                let template = device.interfaces[0].clone();
                device.interfaces = interfaces
                    .iter()
                    .map(|(name, role)| nobs_core::sot::Interface {
                        name: name.to_string(),
                        role: role.map(str::to_string),
                        ..template.clone()
                    })
                    .collect();
            }
            model.apply(Update::Devices(Ok(devices)));
            model.apply(nodes(&[SRL1, SRL2]));
            (way, model)
        })
    }

    #[test]
    fn f_on_a_loopback_row_opens_no_form_and_gives_the_reason_in_the_notice_and_the_menu() {
        for (way, model) in simulated_and_ssh(&[(PORT, PEER), ("system0", LOOPBACK)]) {
            let mut model = on_interfaces(model);
            assert!(ready_in_menu(&model, 'F'), "{way}");
            assert!(key_line(&model, 200).concat().contains("F flap"), "{way}");
            ch(&mut model, 'j');

            assert!(!key_line(&model, 200).concat().contains("F flap"), "{way}");
            let rows = model.menu_rows();
            let (action, reason) = rows.iter().find(|(action, _)| action.key == 'F').unwrap();
            assert_eq!(reason.as_deref(), Some(NO_LOOPBACK), "{way}");
            assert_eq!(
                crate::actions::menu_word(action, reason.is_some(), &model),
                "cannot run here",
                "{way}"
            );
            let command = match way {
                "simulated" => "type nobs flap-interface",
                _ => "type nobs device flap",
            };
            assert_eq!(model.menu_typed(action).as_deref(), Some(command), "{way}");
            assert_eq!(ch(&mut model, 'F'), [], "{way}");
            assert!(model.flap_form().is_none(), "{way}");
            assert_eq!(model.notice(), Some(NO_LOOPBACK), "{way}");
        }
    }

    #[test]
    fn the_flap_form_from_the_device_list_never_reaches_a_loopback() {
        let interfaces = [
            ("system0", LOOPBACK),
            (PORT, PEER),
            ("lo0", LOOPBACK),
            (SECOND_PORT, PEER),
        ];
        for (way, mut model) in simulated_and_ssh(&interfaces) {
            assert_eq!(ch(&mut model, 'F'), [], "{way}");
            let mut reached = vec![model.flap_form().expect(way).interface().to_string()];
            for pressed in [KeyCode::Right, KeyCode::Right, KeyCode::Left, KeyCode::Left] {
                code(&mut model, pressed);
                reached.push(model.flap_form().unwrap().interface().to_string());
            }
            assert_eq!(
                reached,
                [PORT, SECOND_PORT, SECOND_PORT, PORT, PORT],
                "{way}"
            );
        }
        for (way, mut model) in simulated_and_ssh(&[("system0", LOOPBACK)]) {
            assert_eq!(ch(&mut model, 'F'), [], "{way}");
            assert!(model.flap_form().is_none(), "{way}");
            assert_eq!(model.notice(), Some(NO_LOOPBACK), "{way}");
        }
    }

    #[test]
    fn the_flap_form_from_the_device_list_never_reaches_an_interface_the_driver_refuses() {
        let interfaces = [
            ("mgmt0", None),
            (PORT, PEER),
            ("ethernet-1/1 x", PEER),
            (SECOND_PORT, PEER),
        ];
        let reached = |model: &mut Model| {
            assert_eq!(ch(model, 'F'), []);
            let mut reached = vec![model.flap_form().unwrap().interface().to_string()];
            for pressed in [KeyCode::Right, KeyCode::Right, KeyCode::Left, KeyCode::Left] {
                code(model, pressed);
                reached.push(model.flap_form().unwrap().interface().to_string());
            }
            reached
        };
        let fit = [PORT, SECOND_PORT, SECOND_PORT, PORT, PORT];
        let [(_, mut simulated), (_, mut ssh)] = simulated_and_ssh(&interfaces);
        assert_eq!(reached(&mut ssh), fit);
        assert_eq!(
            reached(&mut simulated),
            ["mgmt0", PORT, "ethernet-1/1 x", PORT, "mgmt0"]
        );
        let [(_, mut known), _] = simulated_and_ssh(&interfaces);
        known.apply(nodes(&["srl1"]));
        assert_eq!(reached(&mut known), fit);

        let [_, (_, mut none)] = simulated_and_ssh(&[("mgmt0", None), ("ethernet-1/1 x", PEER)]);
        assert_eq!(ch(&mut none, 'F'), []);
        assert!(none.flap_form().is_none());
        assert_eq!(
            none.notice(),
            Some("nobs: flap nobs-t-srl1: mgmt0 is the management interface")
        );
    }

    #[test]
    fn y_on_a_simulated_flap_the_rule_asks_for_runs_it_at_once_without_a_login() {
        let mut model = devices_model(environment_located("infrahub"));
        model.lookup = finding(None, None);
        model.environment = Some(written(nobs_core::environment::Allow::Ask));
        flap_asked(&mut model);
        assert_eq!(
            asked_text(&model),
            "Flap ethernet-1/1 on srl1: down for 60 seconds, 2 times? y/n"
        );

        let commands = ch(&mut model, 'y');

        assert!(model.login_entry().is_none());
        assert!(
            matches!(&commands[..], [Command::Run { login, .. }] if *login == Login::default()),
            "{commands:?}"
        );
    }

    #[test]
    fn a_question_keeps_its_keys_on_the_last_row_when_a_notice_is_set() {
        let mut model = on_interfaces(lab_devices_model());
        flap_asked(&mut model);
        model.notice = Some("a notice".to_string());

        assert_eq!(key_line(&model, 60), [" y yes  Esc no"]);
    }

    #[test]
    fn an_interface_named_lo0_with_no_role_is_still_offered() {
        for (way, model) in simulated_and_ssh(&[("lo0", None)]) {
            let mut model = on_interfaces(model);
            assert!(ready_in_menu(&model, 'F'), "{way}");

            assert_eq!(ch(&mut model, 'F'), [], "{way}");

            assert_eq!(model.flap_form().expect(way).interface(), "lo0");
        }
    }

    #[test]
    fn in_an_environment_g_s_big_g_and_big_p_give_no_command_and_say_they_need_lab_nodes() {
        for key in ['g', 's', 'G', 'P'] {
            let mut model = devices_model(environment_located("infrahub"));
            let name = model.selected_device().unwrap().name.clone();
            model.apply(nodes(&[&name]));
            model.apply(intended_of(&[(&name, Ok(&WANTED))]));

            assert_eq!(ch(&mut model, key), [], "{key}");

            assert_eq!(model.notice(), Some(crate::actions::LAB_NODES), "{key}");
            assert_eq!(model.question(), None, "{key}");
            assert_eq!(model.entry(), None, "{key}");
            assert!(model.login_entry().is_none(), "{key}");
            assert!(model.run().is_none(), "{key}");
        }
    }

    #[test]
    fn p_gives_nothing_without_intended_text_in_an_environment_with_no_lab_or_with_no_device() {
        let source = environment_source();
        let mut no_lab = Model::new(Start {
            source: Some(source.clone()),
            home: Workbench::Devices,
            chooser: false,
            ..start(vec![stack("a", &[])])
        });
        no_lab.apply(Update::Devices(Ok(source.devices().unwrap())));
        let mut no_device = with_intended(lab_devices_model());
        no_device.apply(Update::Devices(Ok(Vec::new())));
        let mut failed_text = lab_devices_model();
        failed_text.apply(intended_of(&[(SRL1, Err(Failure::Other("x".to_string())))]));
        let mut environment = devices_model(environment_located("infrahub"));
        environment.apply(intended_of(&[("srl1", Ok(&WANTED)), ("srl2", Ok(&WANTED))]));
        no_lab.apply(intended_of(&[("srl1", Ok(&WANTED)), ("srl2", Ok(&WANTED))]));
        let models = [
            ("no intended text", lab_devices_model()),
            ("an error in the text", failed_text),
            ("environment", environment),
            ("no lab", no_lab),
            ("no device", no_device),
        ];
        for (name, mut model) in models {
            let tab = model.tab();

            assert_eq!(ch(&mut model, 'P'), [], "{name}");

            assert!(model.run().is_none(), "{name}");
            assert_eq!(model.question(), None, "{name}");
            assert!(model.login_entry().is_none(), "{name}");
            let need = match name {
                "no intended text" | "an error in the text" => crate::actions::INTENDED,
                "no device" => "P works on a device",
                _ => crate::actions::LAB_NODES,
            };
            assert_eq!(model.notice(), Some(need), "{name}");
            assert_eq!(model.tab(), tab, "{name}");
            let line = key_line(&model, 200).concat();
            assert!(!line.contains("P push"), "{name}: {line}");
        }
        for model in [
            devices_model(environment_located("infrahub")),
            lab_devices_model(),
        ] {
            let pushes = help_entries(&model)
                .into_iter()
                .filter(|(key, _)| key == "P")
                .count();
            assert_eq!(pushes, usize::from(model.lab_with_nodes()));
        }
    }

    #[test]
    fn every_end_of_a_push_collects_the_folder_also_when_the_intended_text_changed_meanwhile() {
        let ends = [End::Exited(0), End::Exited(1), End::Exited(3), End::Stopped];
        for end in ends {
            let mut model = with_intended(lab_devices_model());
            ch(&mut model, 'P');
            ch(&mut model, 'y');

            let ended = model.apply(Update::ActionEnded(end));

            assert_eq!(ended, [Command::Collect(check_folder())], "{end:?}");
        }
        let mut changed = with_intended(lab_devices_model());
        ch(&mut changed, 'P');
        ch(&mut changed, 'y');
        changed.apply(intended_of(&[(SRL1, Err(Failure::Other("x".to_string())))]));

        let ended = changed.apply(Update::ActionEnded(End::Exited(0)));

        assert_eq!(ended, [Command::Collect(check_folder())]);
    }

    #[test]
    fn a_stopped_push_says_not_known_for_its_device_collects_its_folder_and_keeps_the_cell() {
        for end in [End::Stopped, End::NotStopped { group: 7 }] {
            let mut model = with_intended(lab_devices_model());
            ch(&mut model, 'j');
            fetched(&mut model, &OTHER[..1], "13:45:08");
            ch(&mut model, 'P');
            ch(&mut model, 'y');

            let ended = model.apply(Update::ActionEnded(end));

            assert_eq!(ended, [Command::Collect(check_folder())], "{end:?}");
            assert_eq!(
                model.run().unwrap().lines.last(),
                Some(&device::not_known_line(SRL2)),
                "{end:?}"
            );
            assert_eq!(model.agreement(SRL2), Agreement::Missing(1), "{end:?}");
        }
    }

    #[test]
    fn a_push_that_ends_by_itself_says_nothing_of_not_known() {
        for end in [End::Exited(1), End::Exited(3)] {
            let mut model = with_intended(lab_devices_model());
            ch(&mut model, 'j');
            ch(&mut model, 'P');
            ch(&mut model, 'y');

            let ended = model.apply(Update::ActionEnded(end));

            assert_eq!(ended, [Command::Collect(check_folder())], "{end:?}");
            let lines = &model.run().unwrap().lines;
            assert!(!lines.contains(&device::not_known_line(SRL2)), "{end:?}");
        }
    }

    #[test]
    fn the_push_question_counts_the_lines_as_the_pushed_line_does_without_blank_lines() {
        let mut model = lab_devices_model();
        model.apply(intended_of(&[(SRL1, Ok(&[WANTED[0], "", WANTED[1]]))]));
        let count = intended::lines(model.intended_text(SRL1).unwrap()).count();
        let pushed = device::pushed_line(SRL1, count);
        let lines = pushed.strip_prefix(&format!("{SRL1}  pushed ")).unwrap();

        ch(&mut model, 'P');

        assert_eq!(lines, "2 lines");
        assert_eq!(asked_text(&model), push_question(SRL1, lines));
    }

    #[test]
    fn a_text_with_a_blank_line_counts_the_same_in_the_question_and_in_the_pushed_line_of_its_run()
    {
        let mut model = lab_devices_model();
        model.apply(intended_of(&[(SRL1, Ok(&[WANTED[0], "", WANTED[1]]))]));
        let pushed = format!("{SRL1}  pushed 2 lines");

        ch(&mut model, 'P');
        assert_eq!(asked_text(&model), push_question(SRL1, "2 lines"));
        ch(&mut model, 'y');
        model.apply(Update::ActionLine(pushed.clone()));
        model.apply(Update::ActionEnded(End::Stopped));

        let lines = &model.run().unwrap().lines;
        assert!(lines.contains(&pushed), "{lines:?}");
        assert!(!lines.contains(&device::not_known_line(SRL1)), "{lines:?}");
    }

    #[test]
    fn a_push_stopped_after_its_pushed_line_says_nothing_of_not_known() {
        for end in [End::Stopped, End::NotStopped { group: 7 }] {
            let mut model = with_intended(lab_devices_model());
            ch(&mut model, 'j');
            ch(&mut model, 'P');
            ch(&mut model, 'y');
            let count = intended::lines(model.intended_text(SRL2).unwrap()).count();
            let pushed = device::pushed_line(SRL2, count);
            model.apply(Update::ActionLine(pushed.clone()));

            let ended = model.apply(Update::ActionEnded(end));

            assert_eq!(ended, [Command::Collect(check_folder())], "{end:?}");
            let lines = &model.run().unwrap().lines;
            assert!(!lines.contains(&device::not_known_line(SRL2)), "{end:?}");
            assert!(lines.contains(&pushed), "{end:?}");
        }
    }

    #[test]
    fn a_stopped_check_collects_and_says_nothing_of_a_push() {
        let mut model = with_intended(lab_devices_model());
        ch(&mut model, 'G');

        let ended = model.apply(Update::ActionEnded(End::Stopped));

        assert_eq!(ended, [Command::Collect(check_folder())]);
        let lines = &model.run().unwrap().lines;
        assert!(
            !lines.iter().any(|line| line.contains("not known")),
            "{lines:?}"
        );
    }

    fn pushed_and_checked(device: &str, fetched: Result<Vec<String>, String>, code: i32) -> Model {
        let mut model = with_intended(lab_devices_model());
        at_clock(&mut model, "13:45:08");
        if device == SRL2 {
            ch(&mut model, 'j');
        }
        ch(&mut model, 'P');
        ch(&mut model, 'y');
        assert_eq!(
            model.apply(Update::ActionEnded(End::Exited(code))),
            [Command::Collect(check_folder())]
        );
        model.apply(Update::Checked(vec![(device.to_string(), fetched)]));
        model
    }

    #[test]
    fn after_a_push_the_cell_and_the_config_header_come_from_its_fetch_with_no_g() {
        let synced = pushed_and_checked(SRL1, Ok(owned(&WANTED)), 0);
        assert_eq!(synced.agreement(SRL1), Agreement::InSync);
        assert_eq!(synced.config_of(SRL1), kept(&WANTED, "13:45:08").as_ref());
        let view = synced.intended_view().unwrap();
        assert_eq!((view.fetched, view.missing), (Some("13:45:08"), Some(0)));

        let short = pushed_and_checked(SRL1, Ok(owned(&WANTED[..3])), 3);
        assert_eq!(short.agreement(SRL1), Agreement::Missing(1));
        assert_eq!(short.intended_view().unwrap().missing, Some(1));

        let failed = pushed_and_checked(SRL1, Err("no answer in 10 seconds".to_string()), 3);
        assert_eq!(failed.agreement(SRL1), Agreement::Failed);
        assert_eq!(failed.fetch_error(SRL1), Some("no answer in 10 seconds"));

        let second = pushed_and_checked(SRL2, Ok(owned(&OTHER)), 0);
        assert_eq!(second.agreement(SRL2), Agreement::InSync);
        assert_eq!(second.agreement(SRL1), Agreement::Unknown);
    }

    #[test]
    fn only_g_s_big_g_big_p_big_f_and_t_reach_a_device_and_no_update_starts_a_command_on_one() {
        let reaching: Vec<char> = ACTIONS
            .iter()
            .chain([&SHELL])
            .filter(|action| action.words().first() == Some(&"device"))
            .map(|action| action.key)
            .collect();
        assert_eq!(reaching, ['g', 's', 'G', 'P', 'F', 't']);

        let mut model = lab_devices_model();
        model.apply(intended_of(&[(SRL1, Ok(&WANTED))]));
        ch(&mut model, 'G');
        let updates = [
            Update::ActionLine("nobs-t-srl1  in sync".to_string()),
            Update::ActionError("nobs: ssh nobs-t-srl2: no answer in 10 seconds".to_string()),
            Update::ActionEnded(End::Exited(1)),
            Update::Checked(vec![
                (SRL1.to_string(), Ok(owned(&WANTED))),
                (
                    CEOS.to_string(),
                    Err(device::Error::AuthenticationFailed.to_string()),
                ),
            ]),
            intended_of(&[(SRL1, Ok(&ON_DEVICE))]),
            Update::Devices(Ok(lab_vars_source("book-lab/containerlab/lab_vars.yml")
                .devices()
                .unwrap())),
            Update::Nodes(Ok(Vec::new())),
        ];
        for update in updates {
            let said = format!("{update:?}");
            let commands = model.apply(update);
            let reaches = commands
                .iter()
                .any(|command| matches!(command, Command::Run { .. } | Command::TermOpen { .. }));
            assert!(!reaches, "{said}: {commands:?}");
        }
        assert_eq!(model.run().unwrap().words, "device check");
    }

    #[test]
    fn an_error_of_the_intended_text_is_said_with_the_command_words_and_the_list_still_moves() {
        let words = "templates/srl.j2: undefined value (in srl.j2:2)";
        let mut model = on_intended(Err(Failure::Other(words.to_string())));

        let view = model.intended_view().unwrap();
        assert_eq!(view.error.as_deref(), Some(words));
        assert_eq!((view.rows, view.missing), (Vec::new(), None));

        code(&mut model, KeyCode::Esc);
        ch(&mut model, 'j');
        assert_eq!(model.selected_device().unwrap().name, "nobs-t-srl2");
    }

    #[test]
    fn with_no_template_the_tab_keeps_the_running_view_of_today_and_v_does_nothing() {
        let words = "no template for kind nokia_srlinux: expected templates/srl.j2";
        let mut model = on_intended(Err(Failure::NoTemplate(words.to_string())));
        fetched(&mut model, &ON_DEVICE, "13:45:08");

        assert_eq!(ch(&mut model, 'v'), []);

        assert_eq!(model.intended_view(), None);
        assert!(!model.has_template());
        assert_eq!(model.no_template(), Some(words));
        assert_eq!(model.config().unwrap().2, ON_DEVICE);
    }

    #[test]
    fn v_switches_the_view_goes_back_to_the_top_and_keeps_the_filter() {
        let mut model = on_intended(Ok(&WANTED));
        fetched(&mut model, &ON_DEVICE, "13:45:08");
        ch(&mut model, '/');
        typed(&mut model, "9000");
        code(&mut model, KeyCode::Enter);
        assert_eq!(
            rows(&model),
            [('+', WANTED[1]), ('-', ON_DEVICE[1]), ('+', WANTED[3])]
        );
        ch(&mut model, 'j');

        ch(&mut model, 'v');

        assert_eq!(model.intended_view(), None);
        assert_eq!(model.config().unwrap().2, Vec::<&str>::new());
        assert_eq!(scroll(&model), 0);
        ch(&mut model, 'j');
        ch(&mut model, 'v');
        assert_eq!(scroll(&model), 0);
        assert_eq!(
            rows(&model),
            [('+', WANTED[1]), ('-', ON_DEVICE[1]), ('+', WANTED[3])]
        );
    }

    #[test]
    fn n_and_shift_n_put_the_next_and_the_previous_difference_on_the_top_row() {
        let mut model = on_intended(Ok(&WANTED));
        ch(&mut model, 'n');
        assert_eq!(scroll(&model), 0);
        fetched(&mut model, &ON_DEVICE, "13:45:08");

        let mut tops = Vec::new();
        for key in ['n', 'n', 'n', 'N', 'N', 'k', 'j', 'j', 'n', 'j', 'j', 'N'] {
            ch(&mut model, key);
            tops.push((key, scroll(&model)));
        }

        assert_eq!(
            tops,
            [
                ('n', 1),
                ('n', 4),
                ('n', 4),
                ('N', 1),
                ('N', 1),
                ('k', 0),
                ('j', 1),
                ('j', 2),
                ('n', 4),
                ('j', 4),
                ('j', 4),
                ('N', 1),
            ]
        );
    }

    #[test]
    fn shift_n_goes_to_the_nearest_difference_above() {
        let mut model = on_intended(Ok(&["set / a x", "set / b y", "set / c z"]));
        fetched(&mut model, &ON_DEVICE, "13:45:08");
        ch(&mut model, 'j');
        ch(&mut model, 'j');

        ch(&mut model, 'N');

        assert_eq!(scroll(&model), 1);
    }

    #[test]
    fn with_no_template_v_keeps_the_scroll_and_a_later_template_opens_the_intended_view() {
        let words = "no template for kind nokia_srlinux: expected templates/srl.j2";
        let mut model = on_intended(Err(Failure::NoTemplate(words.to_string())));
        fetched(&mut model, &ON_DEVICE, "13:45:08");
        ch(&mut model, 'j');

        ch(&mut model, 'v');

        assert_eq!(scroll(&model), 1);
        model.apply(intended_of(&[("nobs-t-srl1", Ok(&WANTED))]));
        assert!(model.intended_view().is_some());
    }

    #[test]
    fn v_n_and_an_intended_update_start_no_command() {
        let mut model = lab_devices_model();
        let mut commands = model.apply(intended_of(&[("nobs-t-srl1", Ok(&WANTED))]));
        code(&mut model, KeyCode::Enter);
        ch(&mut model, ']');
        ch(&mut model, ']');
        for key in ['n', 'N', 'v', 'n', 'N', 'v'] {
            commands.extend(ch(&mut model, key));
        }
        commands.extend(model.apply(intended_of(&[("nobs-t-srl1", Ok(&ON_DEVICE))])));

        assert_eq!(commands, []);
        assert!(model.run().is_none());
    }

    #[test]
    fn an_intended_update_reaches_the_view_of_its_own_device() {
        let mut model = on_intended(Ok(&WANTED));
        model.apply(intended_of(&[
            ("nobs-t-srl1", Ok(&WANTED[..1])),
            ("nobs-t-srl2", Ok(&ON_DEVICE[3..])),
        ]));
        assert_eq!(rows(&model), [(' ', WANTED[0])]);

        code(&mut model, KeyCode::Esc);
        ch(&mut model, 'j');

        assert_eq!(rows(&model), [(' ', ON_DEVICE[3])]);
        model.apply(intended_of(&[("nobs-t-srl1", Ok(&WANTED))]));
        assert_eq!(model.intended_view(), None);
    }

    #[test]
    fn v_n_and_shift_n_are_in_the_key_line_and_the_help_only_where_a_template_exists() {
        let help = |model: &Model| {
            let entries = help_entries(model);
            let at = entries.iter().position(|(key, _)| key == "t").unwrap();
            entries[at + 1..]
                .iter()
                .take(2)
                .map(|(key, meaning)| format!("{key} {meaning}"))
                .collect::<Vec<_>>()
        };
        let line = |model: &Model, width| {
            let line = key_line(model, width).concat();
            let own: Vec<&str> = line
                .trim()
                .split("  ")
                .skip_while(|hint| hint.starts_with("[ ]") || hint.starts_with("Esc"))
                .collect();
            format!(" {}", own.join("  "))
        };
        let mut model = on_intended(Ok(&WANTED));
        assert!(line(&model, 100).starts_with(" v running  / filter"));
        fetched(&mut model, &ON_DEVICE, "13:46:00");
        assert_eq!(line(&model, 60), " v running  a actions  ? help");
        assert!(
            line(&model, 100).starts_with(" v running  n N next/previous difference  a actions")
        );
        assert_eq!(
            help(&model),
            [
                "v intended or running config",
                "n N next/previous difference"
            ]
        );

        ch(&mut model, 'v');
        assert!(line(&model, 100).starts_with(" v intended  / filter"));

        let error = on_intended(Err(Failure::Other("nobs-t-error".to_string())));
        assert!(line(&error, 100).starts_with(" v running  / filter"));

        for model in [
            on_intended(Err(Failure::NoTemplate("nobs-t-none".to_string()))),
            on_config(&entries(3)),
        ] {
            assert!(line(&model, 100).starts_with(" / filter"));
            assert!(!help(&model).iter().any(|entry| entry.starts_with('v')));
        }
    }

    #[test]
    fn s_runs_device_run_with_the_text_as_one_argument() {
        let lab = book_dir();
        let mut model = lab_devices_model();

        assert_eq!(ch(&mut model, 's'), []);
        assert_eq!(model.entry(), Some(("nobs-t-srl1", "")));
        typed(&mut model, "show version");
        assert_eq!(model.entry(), Some(("nobs-t-srl1", "show version")));
        let commands = code(&mut model, KeyCode::Enter);

        assert_eq!(
            commands,
            [nobs(&[
                "--environment",
                &lab,
                "device",
                "run",
                "--yes",
                "nobs-t-srl1",
                "show version"
            ])]
        );
        assert_eq!(model.entry(), None);
        assert!(!model.typing());
        assert_eq!(model.tab(), Tab::Overview);
        assert_eq!(
            model.run().unwrap().words.replace(NO_BREAK, " "),
            "device run nobs-t-srl1 show version"
        );
    }

    #[test]
    fn the_entry_of_s_takes_every_key_as_text() {
        let mut model = lab_devices_model();
        model.apply(every_service_up(0));
        model.apply(Update::Alerts(Err("refused".to_string())));
        ch(&mut model, 's');
        let before = (model.workbench(), model.focus(), model.tab());

        for typed in "q g x ? 1  r o".chars() {
            assert_eq!(ch(&mut model, typed), [], "{typed}");
        }

        assert!(!model.quit());
        assert!(model.run().is_none());
        assert!(!model.help());
        assert!(!model.run_pane());
        assert!(model.error().is_some());
        assert_eq!((model.workbench(), model.focus(), model.tab()), before);
        assert_eq!(model.entry(), Some(("nobs-t-srl1", "q g x ? 1  r o")));
        let commands = code(&mut model, KeyCode::Enter);
        let Some(Command::Run { args, .. }) = commands.first() else {
            panic!("{commands:?}");
        };
        assert_eq!(commands.len(), 1);
        assert_eq!(args.last(), Some(&OsString::from("q g x ? 1  r o")));
    }

    #[test]
    fn esc_and_an_empty_text_run_nothing() {
        for keys in [
            vec![KeyCode::Char('s'), KeyCode::Char('w'), KeyCode::Esc],
            vec![KeyCode::Char('s'), KeyCode::Enter],
            vec![
                KeyCode::Char('s'),
                KeyCode::Char('w'),
                KeyCode::Backspace,
                KeyCode::Enter,
            ],
        ] {
            let mut model = lab_devices_model();
            let commands: Vec<Command> =
                keys.iter().flat_map(|key| code(&mut model, *key)).collect();

            assert_eq!(commands, [], "{keys:?}");
            assert!(model.run().is_none(), "{keys:?}");
            assert_eq!(model.entry(), None, "{keys:?}");
            assert!(!model.typing(), "{keys:?}");
            assert_eq!(model.question(), None, "{keys:?}");
        }
    }

    fn asking(user: Option<&'static str>, password: Option<&'static str>) -> Model {
        lab_model_finding(
            "book-lab",
            "book-lab/containerlab/lab_vars.yml",
            finding(user, password),
        )
    }

    fn login(user: Option<&str>, password: Option<&str>) -> Login {
        Login {
            user: user.map(str::to_string),
            password: password.map(|text| Password::new(text.to_string())),
        }
    }

    fn entered(model: &mut Model, text: &str) -> Vec<Command> {
        typed(model, text);
        code(model, KeyCode::Enter)
    }

    fn logged_in(model: &mut Model) -> Vec<Command> {
        let mut commands = ch(model, 'g');
        commands.extend(entered(model, USER));
        commands.extend(entered(model, SECRET));
        commands
    }

    fn fetch(lab: &str, login: Login) -> Vec<Command> {
        vec![
            Command::Run {
                program: PathBuf::from("/bin/nobs"),
                args: os(&["--environment", lab, "device", "fetch", "nobs-t-srl1"]),
                login,
                allowed: granted(),
            },
            Command::OpenTab(Tab::Config),
        ]
    }

    fn device_run(lab: &str, login: Login) -> Command {
        Command::Run {
            program: PathBuf::from("/bin/nobs"),
            args: os(&[
                "--environment",
                lab,
                "device",
                "run",
                "--yes",
                "nobs-t-srl1",
                "show version",
            ]),
            login,
            allowed: granted(),
        }
    }

    fn refusal() -> String {
        device::error_line("nobs-t-srl1", &device::Error::AuthenticationFailed)
    }

    const USER_STEP: &str = " user for the devices:   Enter next  Esc cancel";

    fn frame(model: &Model) -> String {
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| crate::screen::draw(frame, model))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn g_without_a_login_asks_the_user_then_the_password_then_runs_with_the_login() {
        let lab = book_dir();
        let mut model = asking(None, None);

        assert_eq!(ch(&mut model, 'g'), []);
        assert!(model.run().is_none());
        assert_eq!(model.question(), None);
        assert_eq!(model.entry(), None);
        assert_eq!(key_line(&model, 100), [USER_STEP]);
        assert_eq!(entered(&mut model, USER), []);
        assert!(model.run().is_none());
        assert_eq!(
            key_line(&model, 100),
            [" password for nobs-t-x:   Enter run  Esc cancel"]
        );

        let commands = entered(&mut model, SECRET);

        assert_eq!(commands, fetch(&lab, login(Some(USER), Some(SECRET))));
        assert_eq!(model.tab(), Tab::Config);
        assert_eq!(model.run().unwrap().words, "device fetch nobs-t-srl1");
        assert!(!model.typing());
    }

    #[test]
    fn s_without_a_login_asks_the_login_then_the_command_then_runs() {
        let lab = book_dir();
        let mut model = asking(None, None);

        assert_eq!(ch(&mut model, 's'), []);
        assert_eq!(key_line(&model, 100), [USER_STEP]);
        assert_eq!(entered(&mut model, USER), []);
        assert_eq!(
            key_line(&model, 100),
            [" password for nobs-t-x:   Enter next  Esc cancel"]
        );
        assert_eq!(entered(&mut model, SECRET), []);
        assert_eq!(model.entry(), Some(("nobs-t-srl1", "")));
        assert!(model.run().is_none());

        let commands = entered(&mut model, "show version");

        assert_eq!(
            commands,
            [device_run(&lab, login(Some(USER), Some(SECRET)))]
        );
    }

    #[test]
    fn s_under_write_ask_asks_a_yes_after_the_text_and_runs_only_on_y() {
        let lab = book_dir();
        for (answer, ran) in [('y', true), ('n', false)] {
            let mut model = asking(None, None);
            let actions = &mut model.environment.as_mut().unwrap().actions;
            actions.write = nobs_core::environment::Allow::Ask;
            actions.written = true;
            ch(&mut model, 's');
            entered(&mut model, USER);
            entered(&mut model, SECRET);

            assert_eq!(entered(&mut model, "show version"), []);
            assert!(model.run().is_none());
            assert_eq!(
                model.question().unwrap().text(),
                "Run \"show version\" on nobs-t-srl1? y/n"
            );
            let folder = Path::new(&lab).file_name().unwrap().to_string_lossy();
            assert_eq!(
                model
                    .question()
                    .unwrap()
                    .command()
                    .unwrap()
                    .replace(NO_BREAK, " "),
                format!("nobs --environment {folder} device run --yes nobs-t-srl1 show version")
            );

            let expected: Vec<Command> = if ran {
                vec![device_run(&lab, login(Some(USER), Some(SECRET)))]
            } else {
                Vec::new()
            };
            assert_eq!(ch(&mut model, answer), expected);
            assert_eq!(model.run().is_some(), ran);
        }
    }

    #[test]
    fn only_the_missing_part_is_asked_and_a_whole_login_asks_nothing() {
        let lab = book_dir();
        let mut user_found = asking(Some(USER), None);
        assert_eq!(ch(&mut user_found, 'g'), []);
        assert_eq!(
            key_line(&user_found, 100),
            [" password for nobs-t-x:   Enter run  Esc cancel"]
        );
        assert_eq!(
            entered(&mut user_found, SECRET),
            fetch(&lab, login(None, Some(SECRET)))
        );

        let mut password_found = asking(None, Some(SECRET));
        assert_eq!(ch(&mut password_found, 'g'), []);
        assert_eq!(
            key_line(&password_found, 100),
            [" user for the devices:   Enter run  Esc cancel"]
        );
        assert_eq!(
            entered(&mut password_found, USER),
            fetch(&lab, login(Some(USER), None))
        );

        let mut whole = asking(Some(USER), Some(SECRET));
        assert_eq!(ch(&mut whole, 'g'), fetch(&lab, Login::default()));
        let mut whole = asking(Some(USER), Some(SECRET));
        assert_eq!(ch(&mut whole, 's'), []);
        assert_eq!(whole.entry(), Some(("nobs-t-srl1", "")));
    }

    #[test]
    fn the_password_shows_one_dot_each_and_reaches_no_frame_argument_line_notice_or_debug() {
        let mut model = asking(None, None);
        let mut frames = Vec::new();
        let mut commands = ch(&mut model, 'g');
        commands.extend(entered(&mut model, USER));
        for letter in SECRET.chars() {
            commands.extend(ch(&mut model, letter));
            frames.push(frame(&model));
        }
        let dots = "•".repeat(SECRET.chars().count());
        assert_eq!(
            key_line(&model, 100),
            [format!(
                " password for nobs-t-x: {dots}  Enter run  Esc cancel"
            )]
        );
        assert!(frames.last().unwrap().contains(&dots));

        commands.extend(code(&mut model, KeyCode::Enter));
        frames.push(frame(&model));
        commands.extend(ch(&mut model, 'g'));
        let notice = model.notice().unwrap_or_default().to_string();
        model.apply(Update::ActionError(refusal()));
        model.apply(Update::ActionEnded(End::Exited(1)));
        frames.push(frame(&model));

        let args: Vec<OsString> = commands
            .iter()
            .filter_map(|command| match command {
                Command::Run { args, .. } => Some(args.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(args.len(), 5);
        assert!(notice.starts_with("one action at a time"), "{notice}");
        for text in [
            frames.concat(),
            format!("{commands:?}"),
            format!("{args:?}"),
            notice,
            format!("{:?}", model.run()),
            model.run().unwrap().lines.concat(),
        ] {
            assert!(!text.contains(SECRET), "{text}");
        }
    }

    #[test]
    fn a_typed_login_the_device_did_not_refuse_serves_every_later_g_and_s() {
        let lab = book_dir();
        let typed = login(Some(USER), Some(SECRET));
        for end in [End::Exited(0), End::Exited(2), End::Stopped] {
            let mut model = asking(None, None);
            assert_eq!(logged_in(&mut model), fetch(&lab, typed.clone()));
            answered(&mut model, &["Hostname : srl1"], end);

            assert_eq!(ch(&mut model, 'g'), fetch(&lab, typed.clone()), "{end:?}");
            answered(&mut model, &[], End::Exited(0));
            assert_eq!(ch(&mut model, 's'), [], "{end:?}");
            assert_eq!(model.entry(), Some(("nobs-t-srl1", "")), "{end:?}");
            assert_eq!(
                entered(&mut model, "show version"),
                [device_run(&lab, typed.clone())],
                "{end:?}"
            );
        }
    }

    #[test]
    fn a_refused_typed_login_is_forgotten_and_no_other_end_forgets_it() {
        let lab = book_dir();
        let mut model = asking(None, None);
        logged_in(&mut model);
        model.apply(Update::ActionError(refusal()));
        model.apply(Update::ActionEnded(End::Exited(1)));
        assert_eq!(model.run().unwrap().lines, [refusal()]);

        assert_eq!(ch(&mut model, 'g'), []);
        assert_eq!(key_line(&model, 100), [USER_STEP]);

        let unreachable = device::Error::Unreachable {
            host: "clab-nobs-t-dev-nobs-t-srl1".to_string(),
            reason: "timed out".to_string(),
        };
        let kept = [
            (
                device::error_line("nobs-t-srl1", &unreachable),
                End::Exited(1),
            ),
            (
                device::error_line("nobs-t-srl1", &device::Error::NoAnswer),
                End::Exited(1),
            ),
            (
                device::error_line("nobs-t-srl1", &device::Error::NoDriver("ceos".into())),
                End::Exited(1),
            ),
            (
                device::error_line("nobs-t-srl1", &device::Error::MissingCredentials),
                End::Exited(1),
            ),
            (
                "nobs: cannot run nobs: fake launcher failure".to_string(),
                End::Exited(1),
            ),
            ("Parsing error: Unknown token".to_string(), End::Exited(1)),
            (refusal(), End::Stopped),
            (refusal(), End::Exited(2)),
            (
                device::error_line("nobs-t-srl2", &device::Error::AuthenticationFailed),
                End::Exited(1),
            ),
        ];
        for (line, end) in kept {
            let mut model = asking(None, None);
            logged_in(&mut model);
            model.apply(Update::ActionError(line.clone()));
            model.apply(Update::ActionEnded(end));

            assert_eq!(
                ch(&mut model, 'g'),
                fetch(&lab, login(Some(USER), Some(SECRET))),
                "{line} {end:?}"
            );
        }
        let kept = [
            vec![Update::ActionLine(
                "Error: authentication failed".to_string(),
            )],
            vec![
                Update::ActionError(refusal()),
                Update::ActionLine("Hostname : srl1".to_string()),
            ],
        ];
        for updates in kept {
            let mut model = asking(None, None);
            logged_in(&mut model);
            let seen = format!("{updates:?}");
            for update in updates {
                model.apply(update);
            }
            model.apply(Update::ActionEnded(End::Exited(1)));

            assert_eq!(
                ch(&mut model, 'g'),
                fetch(&lab, login(Some(USER), Some(SECRET))),
                "{seen}"
            );
        }
    }

    #[test]
    fn a_refused_login_found_in_the_shell_or_the_files_opens_nothing_and_shows_the_line_each_time()
    {
        let lab = book_dir();
        let mut model = asking(Some(USER), Some(SECRET));
        for round in 0..2 {
            assert_eq!(
                ch(&mut model, 'g'),
                fetch(&lab, Login::default()),
                "{round}"
            );
            model.apply(Update::ActionError(refusal()));
            model.apply(Update::ActionEnded(End::Exited(1)));

            assert_eq!(model.run().unwrap().lines, [refusal()], "{round}");
            assert!(model.login_entry().is_none(), "{round}");
            assert!(!model.typing(), "{round}");
        }
    }

    #[test]
    fn at_each_login_step_the_keys_do_what_they_do_in_the_entry_of_s() {
        for password_step in [false, true] {
            let open = || {
                let mut model = asking(None, None);
                ch(&mut model, 'g');
                if password_step {
                    entered(&mut model, USER);
                }
                model
            };
            let mut model = open();
            model.apply(every_service_up(0));
            model.apply(Update::Alerts(Err("refused".to_string())));
            let before = (model.workbench(), model.focus(), model.tab());
            for letter in "q g x ? 1  r o".chars() {
                assert_eq!(ch(&mut model, letter), [], "{letter}");
            }
            for key in [KeyCode::Tab, KeyCode::Up, KeyCode::Backspace] {
                assert_eq!(code(&mut model, key), [], "{key:?}");
            }
            assert!(!model.quit());
            assert!(!model.help());
            assert!(model.run().is_none());
            assert!(model.typing());
            assert!(model.error().is_some());
            assert_eq!((model.workbench(), model.focus(), model.tab()), before);
            let shown = if password_step {
                "•".repeat(13)
            } else {
                "q g x ? 1  r ".to_string()
            };
            let line = key_line(&model, 100).concat();
            assert!(line.contains(&format!(": {shown}  Enter")), "{line}");

            for keys in [
                vec![KeyCode::Esc],
                vec![KeyCode::Char('w'), KeyCode::Esc],
                vec![KeyCode::Enter],
                vec![KeyCode::Char('w'), KeyCode::Backspace, KeyCode::Enter],
            ] {
                let mut model = open();
                let commands: Vec<Command> =
                    keys.iter().flat_map(|key| code(&mut model, *key)).collect();

                assert_eq!(commands, [], "{password_step} {keys:?}");
                assert!(model.run().is_none(), "{password_step} {keys:?}");
                assert!(!model.typing(), "{password_step} {keys:?}");
                assert!(model.login_entry().is_none(), "{password_step} {keys:?}");
                assert_eq!(ch(&mut model, 'g'), [], "{password_step} {keys:?}");
                assert_eq!(
                    key_line(&model, 100),
                    [USER_STEP],
                    "{password_step} {keys:?}"
                );
            }

            let mut model = open();
            let control_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
            assert_eq!(handle(&mut model, control_c), [Command::Quit]);
            assert!(model.quit());
        }
    }

    #[test]
    fn a_typed_value_of_only_spaces_is_no_login_part_and_enter_on_it_cancels_the_prompt() {
        let lab = book_dir();
        for password_step in [false, true] {
            let mut model = asking(None, None);
            ch(&mut model, 'g');
            if password_step {
                entered(&mut model, USER);
            }

            assert_eq!(entered(&mut model, "   "), [], "{password_step}");

            assert!(model.run().is_none(), "{password_step}");
            assert!(model.login_entry().is_none(), "{password_step}");
            assert!(!model.typing(), "{password_step}");
            assert_eq!(ch(&mut model, 'g'), [], "{password_step}");
            assert_eq!(key_line(&model, 100), [USER_STEP], "{password_step}");
        }

        let mut model = asking(None, None);
        ch(&mut model, 'g');
        entered(&mut model, " nobs-t-x ");
        assert_eq!(
            entered(&mut model, SECRET),
            fetch(&lab, login(Some(" nobs-t-x "), Some(SECRET)))
        );
    }

    #[test]
    fn for_s_the_typed_login_is_kept_only_when_the_command_runs() {
        let lab = book_dir();
        for cancel in [KeyCode::Esc, KeyCode::Enter] {
            let mut model = asking(None, None);
            ch(&mut model, 's');
            entered(&mut model, USER);
            entered(&mut model, SECRET);
            assert_eq!(model.entry(), Some(("nobs-t-srl1", "")));

            assert_eq!(code(&mut model, cancel), [], "{cancel:?}");

            assert!(model.run().is_none(), "{cancel:?}");
            assert_eq!(ch(&mut model, 'g'), [], "{cancel:?}");
            assert_eq!(key_line(&model, 100), [USER_STEP], "{cancel:?}");
        }

        let mut model = asking(None, None);
        ch(&mut model, 's');
        entered(&mut model, USER);
        entered(&mut model, SECRET);
        entered(&mut model, "show version");
        answered(&mut model, &[], End::Exited(0));
        assert_eq!(
            ch(&mut model, 'g'),
            fetch(&lab, login(Some(USER), Some(SECRET)))
        );
    }

    #[test]
    fn a_refusal_line_ending_a_run_that_did_not_carry_the_kept_login_keeps_it() {
        let lab = book_dir();
        let typed = login(Some(USER), Some(SECRET));
        let mut model = asking(None, None);
        assert_eq!(logged_in(&mut model), fetch(&lab, typed.clone()));
        answered(&mut model, &[], End::Exited(0));
        let maintenance = ACTIONS.iter().find(|action| action.key == 'm').unwrap();
        assert!(!maintenance.login);

        let asked = model.act(
            maintenance,
            vec![vec![OsString::from("maintenance")]],
            Target::Device("nobs-t-srl1".to_string()),
            typed.clone(),
        );
        assert_eq!(asked, []);
        let started = ch(&mut model, 'y');
        assert!(matches!(&started[..], [Command::Run { login, .. }] if *login == Login::default()));
        model.apply(Update::ActionError(refusal()));
        model.apply(Update::ActionEnded(End::Exited(1)));
        assert_eq!(model.run().unwrap().lines, [refusal()]);

        assert_eq!(ch(&mut model, 'g'), fetch(&lab, typed));
    }

    #[test]
    fn the_login_prompt_opens_only_where_the_key_would_act() {
        let mut no_device = asking(None, None);
        no_device.apply(Update::Devices(Ok(Vec::new())));
        let source = environment_source();
        let lab = environment_located("infrahub");
        let own = own_row(&lab);
        let mut environment = Model::new(Start {
            lab: Some(lab),
            source: Some(source.clone()),
            home: Workbench::Devices,
            chooser: false,
            login: finding(None, None),
            ..start(vec![own])
        });
        environment.apply(Update::Devices(Ok(source.devices().unwrap())));
        for (name, mut model) in [("no device", no_device), ("environment", environment)] {
            for key in ['g', 's'] {
                assert_eq!(ch(&mut model, key), [], "{name} {key}");
                assert!(model.login_entry().is_none(), "{name} {key}");
                assert!(!model.typing(), "{name} {key}");
            }
        }

        for key in ['g', 's'] {
            let mut busy = asking(None, None);
            ch(&mut busy, '2');
            running(&mut busy);
            ch(&mut busy, '1');

            assert_eq!(ch(&mut busy, key), [], "{key}");

            assert_eq!(
                busy.notice(),
                Some("one action at a time: a up is running"),
                "{key}"
            );
            assert!(busy.login_entry().is_none(), "{key}");
            assert!(!busy.typing(), "{key}");
        }
    }

    #[test]
    fn an_action_that_does_not_log_in_starts_without_the_kept_login() {
        let mut model = asking(None, None);
        logged_in(&mut model);
        answered(&mut model, &[], End::Exited(0));
        ch(&mut model, '2');

        let mut commands = ch(&mut model, 's');
        answered(&mut model, &[], End::Exited(0));
        commands.extend(ch(&mut model, 'u'));

        let logins: Vec<&Login> = commands
            .iter()
            .filter_map(|command| match command {
                Command::Run { login, .. } => Some(login),
                _ => None,
            })
            .collect();
        assert_eq!(logins, [&Login::default(), &Login::default()]);
    }

    #[test]
    fn the_login_is_looked_up_again_at_each_key() {
        let lab = book_dir();
        let held = Arc::new(std::sync::Mutex::new((Some(USER), Some(SECRET))));
        let seen = Arc::clone(&held);
        let mut model = lab_model_finding(
            "book-lab",
            "book-lab/containerlab/lab_vars.yml",
            Arc::new(move |name| {
                let (user, password) = *seen.lock().unwrap();
                finding(user, password)(name)
            }),
        );
        let found = |user, password| *held.lock().unwrap() = (user, password);

        assert_eq!(ch(&mut model, 'g'), fetch(&lab, Login::default()));
        answered(&mut model, &[], End::Exited(0));

        found(None, None);
        assert_eq!(ch(&mut model, 'g'), []);
        assert_eq!(key_line(&model, 100), [USER_STEP]);
        code(&mut model, KeyCode::Esc);

        found(Some(USER), None);
        assert_eq!(ch(&mut model, 'g'), []);
        assert_eq!(
            key_line(&model, 100),
            [" password for nobs-t-x:   Enter run  Esc cancel"]
        );
        code(&mut model, KeyCode::Esc);

        found(Some(USER), Some(SECRET));
        assert_eq!(ch(&mut model, 'g'), fetch(&lab, Login::default()));
    }

    fn measured(overflow: usize, cut_rows: usize) -> Option<RunMeasure> {
        Some(RunMeasure { overflow, cut_rows })
    }

    fn to_run_pane(model: &mut Model) {
        if model.focus() != Focus::Run {
            ch(model, 'o');
        }
    }

    fn pushed(model: &mut Model, lines: std::ops::Range<usize>) {
        for index in lines {
            model.apply(Update::ActionLine(format!("line {index}")));
        }
    }

    #[test]
    fn a_moved_up_view_clamped_by_a_smaller_overflow_is_at_the_end_and_follows_again() {
        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);
        pushed(&mut model, 0..20);
        model.set_run_view(measured(10, 0));
        to_run_pane(&mut model);
        for _ in 0..3 {
            ch(&mut model, 'k');
        }
        assert_eq!((model.run_scroll(), model.run_view.following), (7, false));

        model.set_run_view(measured(4, 0));
        assert_eq!(model.run_scroll(), 4);
        model.set_run_view(measured(12, 0));

        assert_eq!((model.run_scroll(), model.run_view.following), (12, true));
    }

    fn shown_line(model: &Model) -> &str {
        &model.run().unwrap().lines[model.run_scroll()]
    }

    #[test]
    fn tab_never_stops_on_the_run_pane_and_o_keeps_the_focus_there_only_while_it_is_drawn() {
        let mut sonda = sonda_tab();
        code(&mut sonda, KeyCode::Esc);
        let cases = [
            opened(&["a"]),
            sonda,
            devices_model(environment_located("infrahub")),
            book_model(),
        ];
        for mut model in cases {
            let workbench = model.workbench();
            ch(&mut model, 'o');
            model.set_run_view(measured(0, 0));
            assert_eq!(model.focus(), Focus::Run, "{workbench:?}");

            model.set_run_view(None);
            assert!(model.run_pane());
            assert_ne!(model.focus(), Focus::Run, "{workbench:?}");
            model.set_run_view(measured(0, 0));
            for _ in 0..4 {
                code(&mut model, KeyCode::Tab);
                assert_ne!(model.focus(), Focus::Run, "{workbench:?}");
            }

            ch(&mut model, 'o');
            assert_eq!(model.focus(), Focus::Run, "{workbench:?}");
        }
    }

    #[test]
    fn in_the_run_pane_a_opens_the_action_menu_and_the_bottom_line_ends_with_a_actions() {
        let mut model = opened(&["a"]);
        ch(&mut model, 'o');
        model.set_run_view(measured(0, 0));
        assert_eq!(model.focus(), Focus::Run);

        let line = crate::screen::key_line(&model, 100).join("");
        assert!(line.trim_end().ends_with("a actions  ? help"), "{line}");
        let rows = frame_at(&model, 100, 30);
        assert!(
            rows.iter().any(|row| row.contains("a actions  ? help")),
            "{}",
            rows.join("\n")
        );

        ch(&mut model, 'a');
        assert_eq!(model.menu(), Some(0));
    }

    #[test]
    fn esc_and_o_fold_the_pane_and_a_pane_no_longer_drawn_gives_the_focus_to_the_list() {
        for fold in [KeyCode::Esc, KeyCode::Char('o')] {
            let mut model = opened(&["a"]);
            ch(&mut model, 'o');
            model.set_run_view(measured(0, 0));
            to_run_pane(&mut model);

            assert_eq!(code(&mut model, fold), []);

            assert_eq!(
                (model.run_pane(), model.run_drawn(), model.focus()),
                (false, false, Focus::List),
                "{fold:?}"
            );
        }
        let mut model = book_model();
        ch(&mut model, 'o');
        model.set_run_view(measured(0, 0));
        to_run_pane(&mut model);

        model.set_run_view(None);

        assert_eq!(
            (model.run_pane(), model.run_drawn(), model.focus()),
            (true, false, Focus::List)
        );
    }

    #[test]
    fn j_and_k_reach_every_row_of_the_pane_down_to_the_oldest_kept_line() {
        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);
        pushed(&mut model, 0..2100);
        model.set_run_view(measured(1990, 0));
        to_run_pane(&mut model);
        assert_eq!(model.run_scroll(), 1990);

        for _ in 0..1991 {
            ch(&mut model, 'k');
        }
        assert_eq!((model.run_scroll(), shown_line(&model)), (0, "line 100"));
        assert!(!model.run_view.following);

        for _ in 0..1991 {
            code(&mut model, KeyCode::Down);
        }
        assert_eq!((model.run_scroll(), model.run_view.following), (1990, true));
    }

    #[test]
    fn a_moved_up_view_keeps_its_rows_and_f_the_last_row_or_a_new_action_follow_again() {
        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);
        pushed(&mut model, 0..5);
        model.set_run_view(measured(5, 0));
        to_run_pane(&mut model);
        for _ in 0..3 {
            ch(&mut model, 'k');
        }
        assert_eq!((model.run_scroll(), model.run_view.following), (2, false));

        pushed(&mut model, 5..8);
        model.set_run_view(measured(8, 0));
        assert_eq!((model.run_scroll(), model.run_view.following), (2, false));

        ch(&mut model, 'f');
        assert_eq!((model.run_scroll(), model.run_view.following), (8, true));
        pushed(&mut model, 8..9);
        model.set_run_view(measured(9, 0));
        assert_eq!(model.run_scroll(), 9);
        ch(&mut model, 'k');
        assert!(!model.run_view.following);
        ch(&mut model, 'j');
        assert_eq!((model.run_scroll(), model.run_view.following), (9, true));

        pushed(&mut model, 9..2100);
        assert!(model.run_view.cut.is_empty());
        model.set_run_view(measured(1990, 0));
        for _ in 0..10 {
            ch(&mut model, 'k');
        }
        let before = shown_line(&model).to_string();

        pushed(&mut model, 2100..2103);
        assert_eq!(model.run_view.cut, ["line 100", "line 101", "line 102"]);
        model.set_run_view(measured(1990, 3));

        assert_eq!(
            (model.run_scroll(), shown_line(&model)),
            (1977, before.as_str())
        );
        assert!(model.run_view.cut.is_empty());

        model.apply(Update::ActionEnded(End::Exited(0)));
        ch(&mut model, '3');
        ch(&mut model, '2');
        running(&mut model);
        assert_eq!(
            (
                model.run_scroll(),
                model.run_view.following,
                model.run_drawn()
            ),
            (0, true, true)
        );
    }

    #[test]
    fn no_action_key_and_no_key_of_a_list_acts_while_the_run_pane_has_the_focus() {
        for mut model in [
            opened(&["nobs-t-packt"]),
            devices_model(environment_located("infrahub")),
            book_model(),
        ] {
            let workbench = model.workbench();
            ch(&mut model, 'o');
            model.set_run_view(measured(0, 0));
            to_run_pane(&mut model);
            let keys = ACTIONS
                .iter()
                .filter(|action| action.workbench == workbench)
                .map(|action| KeyCode::Char(action.key))
                .chain("/[]l-+".chars().map(KeyCode::Char).chain([KeyCode::Enter]));
            for typed in keys {
                let before = snapshot(&model);

                assert_eq!(code(&mut model, typed), [], "{workbench:?} {typed:?}");

                assert_eq!(snapshot(&model), before, "{workbench:?} {typed:?}");
                assert!(model.run().is_none(), "{workbench:?} {typed:?}");
                assert_eq!(model.question(), None, "{workbench:?} {typed:?}");
                assert_eq!(model.entry(), None, "{workbench:?} {typed:?}");
                match typed {
                    KeyCode::Enter | KeyCode::Char('l') => {
                        assert_eq!(model.notice(), Some("nothing to open here"), "{typed:?}");
                    }
                    _ => assert!(model.notice().is_some(), "{workbench:?} {typed:?}"),
                }
            }
        }
        let mut model = opened(&["nobs-t-packt"]);
        running(&mut model);
        model.set_run_view(measured(0, 0));
        to_run_pane(&mut model);
        let ctrl_c = with(KeyCode::Char('c'), KeyModifiers::CONTROL);

        assert_eq!(handle(&mut model, ctrl_c), [Command::Stop]);
        assert_eq!(state(&model), RunState::Stopping);
    }

    #[test]
    fn r_refreshes_from_the_run_pane_over_the_sonda_tab() {
        let mut model = sonda_tab();
        ch(&mut model, 'o');
        model.set_run_view(measured(0, 0));
        to_run_pane(&mut model);

        assert_eq!(ch(&mut model, 'r'), [Command::Refresh]);
        assert_eq!((model.focus(), model.tab()), (Focus::Run, Tab::Sonda));
    }

    const SRL1: &str = "nobs-t-srl1";
    const SRL2: &str = "nobs-t-srl2";

    fn opened_id(commands: &[Command]) -> Option<u64> {
        commands.iter().find_map(|command| match command {
            Command::TermOpen { id, .. } => Some(*id),
            _ => None,
        })
    }

    fn state_of(model: &Model, device: &str) -> Option<State> {
        model.sessions.of(device).map(|session| session.state)
    }

    fn connecting(typing: bool) -> State {
        State::Connecting { typing }
    }

    fn leave(model: &mut Model) -> Vec<Command> {
        handle(model, with(KeyCode::Char(']'), KeyModifiers::CONTROL))
    }

    fn typing_in_srl1() -> (Model, u64) {
        let mut model = lab_devices_model();
        let id = opened_id(&ch(&mut model, 't')).unwrap();
        (model, id)
    }

    fn terminal_snapshot(model: &Model) -> String {
        format!(
            "{} {:?} {:?} {:?} {:?}",
            snapshot(model),
            model.question(),
            model.notice(),
            state_of(model, SRL1),
            state_of(model, SRL2)
        )
    }

    fn with_devices(names: &[&str]) -> Model {
        let mut model = lab_devices_model();
        let devices = names
            .iter()
            .map(|name| Device {
                name: name.to_string(),
                kind: None,
                site: None,
                role: None,
                asn: None,
                maintenance: false,
                interfaces: Vec::new(),
                sessions: Vec::new(),
            })
            .collect();
        model.apply(Update::Devices(Ok(devices)));
        model
    }

    fn wire_up(
        terminals: &FakeTerminals,
        wires: &mut BTreeMap<u64, Box<dyn Wire>>,
        out: &Sender<Update>,
        commands: Vec<Command>,
    ) {
        for command in commands {
            match command {
                Command::TermOpen {
                    id,
                    program,
                    args,
                    dir,
                    size,
                    login,
                    ..
                } => {
                    let wire = terminals
                        .open(
                            crate::run::Invocation {
                                program: &program,
                                args: &args,
                                login: &login,
                            },
                            &dir,
                            size,
                            id,
                            out.clone(),
                        )
                        .unwrap();
                    wires.insert(id, wire);
                }
                Command::TermWrite { id, bytes } => wires.get_mut(&id).unwrap().write(&bytes),
                Command::TermResize { id, size } => wires.get_mut(&id).unwrap().resize(size),
                Command::TermClose(id) => wires.get_mut(&id).unwrap().close(),
                _ => {}
            }
        }
    }

    #[test]
    fn t_from_the_list_and_from_each_device_tab_opens_the_terminal_and_types_in_it() {
        let tabs = lab_devices_model().device_tabs();
        for from in [None].into_iter().chain(tabs.iter().copied().map(Some)) {
            let mut model = lab_devices_model();
            if let Some(tab) = from {
                code(&mut model, KeyCode::Enter);
                while model.tab() != tab {
                    ch(&mut model, ']');
                }
            }

            let commands = ch(&mut model, 't');

            assert!(opened_id(&commands).is_some(), "{from:?} {commands:?}");
            assert_eq!(
                (model.tab(), model.focus()),
                (Tab::Terminal, Focus::Tabs),
                "{from:?}"
            );
            assert_eq!(
                state_of(&model, SRL1),
                Some(State::Connecting { typing: true }),
                "{from:?}"
            );
        }
    }

    #[test]
    fn the_state_follows_the_keys_and_the_updates() {
        let (mut model, id) = typing_in_srl1();
        let scrolled = |model: &Model| model.drawn_session().unwrap().screen.screen().scrollback();
        assert_eq!(leave(&mut model), []);
        assert_eq!(state_of(&model, SRL1), Some(connecting(false)));
        assert_eq!(ch(&mut model, 't'), []);
        assert_eq!(state_of(&model, SRL1), Some(connecting(true)));

        let lines: String = (1..=60).map(|line| format!("line {line}\r\n")).collect();
        model.apply(Update::TermOutput(id, lines.into_bytes()));
        assert_eq!(state_of(&model, SRL1), Some(State::Typing));
        let ctrl_5 = with(KeyCode::Char('5'), KeyModifiers::CONTROL);
        assert_eq!(handle(&mut model, ctrl_5), []);
        assert_eq!(state_of(&model, SRL1), Some(State::Connected { up: 0 }));

        for _ in 0..3 {
            ch(&mut model, 'k');
        }
        assert_eq!(state_of(&model, SRL1), Some(State::Connected { up: 3 }));
        assert_eq!(scrolled(&model), 3);
        code(&mut model, KeyCode::Down);
        assert_eq!(state_of(&model, SRL1), Some(State::Connected { up: 2 }));
        model.set_shown(24);
        code(&mut model, KeyCode::PageUp);
        assert_eq!(state_of(&model, SRL1), Some(State::Connected { up: 25 }));
        code(&mut model, KeyCode::PageDown);
        assert_eq!(state_of(&model, SRL1), Some(State::Connected { up: 2 }));

        assert_eq!(ch(&mut model, 't'), []);
        assert_eq!(state_of(&model, SRL1), Some(State::Typing));
        assert_eq!(scrolled(&model), 0);

        model.apply(Update::TermEnded(id, 0));
        assert_eq!(
            state_of(&model, SRL1),
            Some(State::Closed {
                why: Closed::ShellEnded,
                up: 0
            })
        );
        assert_eq!(ch(&mut model, 'k'), []);
    }

    #[test]
    fn the_terminal_tab_pages_by_its_rows_less_one() {
        let (mut model, id) = typing_in_srl1();
        let area = ratatui::layout::Rect::new(0, 0, 100, 30);
        model.set_terminal_size(crate::screen::terminal_size(&model, area));
        let lines: String = (1..=80).map(|line| format!("line {line}\r\n")).collect();
        model.apply(Update::TermOutput(id, lines.into_bytes()));
        leave(&mut model);
        crate::measure(&mut model, area);

        for (page, up) in [
            (KeyCode::PageUp, 21),
            (KeyCode::PageUp, 42),
            (KeyCode::PageDown, 21),
        ] {
            code(&mut model, page);
            assert_eq!(state_of(&model, SRL1), Some(State::Connected { up }));
        }
    }

    #[test]
    fn a_page_key_changes_nothing_where_j_is_text() {
        let reach = |build: fn() -> Model, keys: &[KeyEvent]| {
            let mut model = build();
            keys.iter()
                .for_each(|typed| drop(handle(&mut model, *typed)));
            model.set_shown(10);
            model
        };
        let service_log: fn() -> Model = || {
            let mut model = opened(&["a"]);
            with_services(&mut model, &["grafana"]);
            ch(&mut model, 'l');
            ch(&mut model, 'l');
            model
        };
        let observed: fn() -> Model = || {
            let mut model = observability_model(three_alerts());
            let line = labelled(&[("device", "srl1")], 1, "bgp up");
            model.apply(Update::LabLogs(Ok(vec![line])));
            model
        };
        let mut contexts = Vec::new();
        for build in [lab_devices_model, service_log, observed] {
            for digit in ['1', '2', '3', '4'] {
                for tabs in 0..2 {
                    for turns in 0..7 {
                        let mut keys = vec![key(KeyCode::Char(digit))];
                        keys.extend(std::iter::repeat_n(key(KeyCode::Enter), tabs));
                        keys.extend(std::iter::repeat_n(key(KeyCode::Char(']')), turns));
                        keys.push(key(KeyCode::Char('/')));
                        if reach(build, &keys).typing() {
                            contexts.push((build, keys));
                        }
                    }
                }
            }
        }
        let filters = |model: &Model| {
            [
                model.device_filter.typing,
                model.device_logs.filter.typing,
                model.lab_logs.filter.typing,
                model.config_filter.typing,
                model.alert_filter.typing,
                model.metrics_filter.typing,
                model.logs.as_ref().is_some_and(|logs| logs.filter.typing),
            ]
        };
        let seen = contexts.iter().fold([false; 7], |seen, (build, keys)| {
            let typing = filters(&reach(*build, keys));
            std::array::from_fn(|at| seen[at] || typing[at])
        });
        assert_eq!(seen, [true; 7]);
        contexts.extend([
            (
                lab_devices_model as fn() -> Model,
                vec![key(KeyCode::Char('s'))],
            ),
            (|| asking(None, None), vec![key(KeyCode::Char('g'))]),
            (|| opened(&["a"]), vec![key(KeyCode::Char('X'))]),
            (sonda_tab, vec![key(KeyCode::Char('n'))]),
        ]);

        for (build, keys) in &contexts {
            let before = reach(*build, keys);
            assert!(before.types_q() || before.question().is_some(), "{keys:?}");
            let after = |typed: KeyCode| {
                let mut model = reach(*build, keys);
                (code(&mut model, typed), frame(&model))
            };
            for page in [KeyCode::PageDown, KeyCode::PageUp] {
                assert_eq!(after(page), after(KeyCode::F(13)), "{keys:?} {page:?}");
            }
        }
        let (mut model, id) = typing_in_srl1();
        model.set_shown(10);
        for (page, bytes) in [
            (KeyCode::PageDown, b"\x1b[6~"),
            (KeyCode::PageUp, b"\x1b[5~"),
        ] {
            let sent = code(&mut model, page);
            assert_eq!(
                sent,
                [Command::TermWrite {
                    id,
                    bytes: bytes.to_vec()
                }]
            );
        }
    }

    #[test]
    fn every_key_typed_reaches_the_session_as_its_bytes_and_nothing_else() {
        let (mut model, id) = typing_in_srl1();
        let keys: [(KeyEvent, &[u8]); 14] = [
            (key(KeyCode::Char('q')), b"q"),
            (key(KeyCode::Char('?')), b"?"),
            (key(KeyCode::Char('1')), b"1"),
            (key(KeyCode::Tab), b"\t"),
            (key(KeyCode::Esc), b"\x1b"),
            (key(KeyCode::Char('c')), b"c"),
            (key(KeyCode::Char('t')), b"t"),
            (key(KeyCode::Char('j')), b"j"),
            (key(KeyCode::Enter), b"\r"),
            (key(KeyCode::Up), b"\x1b[A"),
            (key(KeyCode::F(5)), b"\x1b[15~"),
            (with(KeyCode::Char('c'), KeyModifiers::CONTROL), b"\x03"),
            (with(KeyCode::Char('x'), KeyModifiers::ALT), b"\x1bx"),
            (with(KeyCode::Char(']'), KeyModifiers::ALT), b"\x1b]"),
        ];
        let before = terminal_snapshot(&model);

        for (typed, bytes) in keys {
            assert_eq!(
                handle(&mut model, typed),
                [Command::TermWrite {
                    id,
                    bytes: bytes.to_vec()
                }],
                "{typed:?}"
            );
            assert_eq!(terminal_snapshot(&model), before, "{typed:?}");
        }
        assert_eq!(code(&mut model, KeyCode::F(13)), []);
        assert_eq!(terminal_snapshot(&model), before);

        model.apply(Update::TermOutput(id, b"\x1b[?1h".to_vec()));
        assert_eq!(
            code(&mut model, KeyCode::Up),
            [Command::TermWrite {
                id,
                bytes: b"\x1bOA".to_vec()
            }]
        );
    }

    fn drawn(model: &Model) -> Option<(u64, String, Vec<String>)> {
        let keys = keymap::rows(keymap::Place::of(model), model, true)
            .iter()
            .filter_map(keymap::Row::line_text)
            .collect();
        model
            .drawn_session()
            .map(|session| (session.id, session.state.word(), keys))
    }

    fn written_to(commands: &[Command]) -> Vec<u64> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::TermWrite { id, .. } => Some(*id),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_refresh_that_moves_the_rows_keeps_typing_and_the_picture_on_the_typed_session() {
        let typing = vec!["Ctrl-] leave (session stays open)".to_string()];
        let mut model = with_devices(&[SRL2, SRL1]);
        opened_id(&ch(&mut model, 't')).unwrap();
        leave(&mut model);
        model.apply(named(&[SRL1, SRL2]));
        let srl1 = opened_id(&ch(&mut model, 't')).unwrap();
        let picture = Some((srl1, "connecting…".to_string(), typing));
        assert_eq!(drawn(&model), picture);

        for rows in [&[SRL2, SRL1][..], &[SRL1]] {
            model.apply(named(rows));

            assert_eq!(drawn(&model), picture, "{rows:?}");
            assert_eq!(
                model.selected_device().map(|device| device.name.as_str()),
                Some(SRL1)
            );
            assert_eq!(
                model.cursor(),
                Cursor::Device(model.device_index(SRL1).unwrap()),
                "{rows:?}"
            );
            assert_eq!(written_to(&ch(&mut model, 'x')), [srl1], "{rows:?}");
            assert_eq!(state_of(&model, SRL1), Some(connecting(true)));
        }
    }

    #[test]
    fn the_key_that_finds_the_typed_device_gone_only_ends_typing() {
        for typed in ['s', 'q'] {
            let (mut model, _) = typing_in_srl1();
            model.apply(named(&[SRL2]));

            let commands = ch(&mut model, typed);

            assert_eq!(commands, [], "{typed}");
            assert_eq!(model.question(), None, "{typed}");
            assert_eq!(model.entry(), None, "{typed}");
            assert!(model.login_entry().is_none(), "{typed}");
            assert!(!model.quit(), "{typed}");
            assert_eq!(state_of(&model, SRL1), Some(connecting(false)), "{typed}");
        }
    }

    #[test]
    fn while_the_window_is_too_small_only_ctrl_close_bracket_and_ctrl_5_act_on_typing() {
        for leaving in [']', '5'] {
            let (mut model, id) = typing_in_srl1();
            model.apply(Update::TermOutput(id, b"$ ".to_vec()));
            small(&mut model, 59, 15);
            let keys = [
                key(KeyCode::Char('x')),
                key(KeyCode::Char('q')),
                key(KeyCode::Enter),
                key(KeyCode::Esc),
                with(KeyCode::Char('c'), KeyModifiers::CONTROL),
            ];
            for typed in keys {
                assert_eq!(handle(&mut model, typed), [], "{typed:?}");
                assert_eq!(state_of(&model, SRL1), Some(State::Typing), "{typed:?}");
            }
            assert!(!model.quit());

            small(&mut model, 60, 15);
            assert_eq!(written_to(&ch(&mut model, 'x')), [id]);

            small(&mut model, 60, 14);
            let key = with(KeyCode::Char(leaving), KeyModifiers::CONTROL);
            assert_eq!(handle(&mut model, key), [], "{leaving}");
            assert_eq!(state_of(&model, SRL1), Some(State::Connected { up: 0 }));
        }
    }

    #[test]
    fn ctrl_close_bracket_and_ctrl_5_leave_typing() {
        for leaving in ['5', ']'] {
            let (mut model, _) = typing_in_srl1();

            let key = with(KeyCode::Char(leaving), KeyModifiers::CONTROL);

            assert_eq!(handle(&mut model, key), [], "{leaving}");
            assert_eq!(state_of(&model, SRL1), Some(connecting(false)), "{leaving}");
        }
    }

    #[test]
    fn no_key_reaches_a_session_not_typed_in() {
        let keys = [
            key(KeyCode::Char('x')),
            key(KeyCode::Char('j')),
            key(KeyCode::Char('?')),
            key(KeyCode::Esc),
            key(KeyCode::Char('t')),
            key(KeyCode::Char('q')),
            key(KeyCode::Enter),
            key(KeyCode::Tab),
            with(KeyCode::Char('d'), KeyModifiers::CONTROL),
        ];
        for typed in keys {
            let (mut model, id) = typing_in_srl1();
            model.apply(Update::TermOutput(id, b"$ ".to_vec()));
            leave(&mut model);

            let commands = handle(&mut model, typed);

            let written = commands
                .iter()
                .any(|command| matches!(command, Command::TermWrite { .. }));
            assert!(!written, "{typed:?} {commands:?}");
        }
    }

    #[test]
    fn the_mark_follows_the_state_of_each_device() {
        let marked = |model: &Model, device: &str| {
            model
                .sessions
                .of(device)
                .is_some_and(|session| session.state.marked())
        };
        let (mut model, id) = typing_in_srl1();
        assert!(marked(&model, SRL1));
        assert!(!marked(&model, SRL2));
        leave(&mut model);
        assert!(marked(&model, SRL1));
        model.apply(Update::TermOutput(id, b"$ ".to_vec()));
        assert!(marked(&model, SRL1));

        model.apply(Update::TermEnded(id, 1));

        assert!(!marked(&model, SRL1));
    }

    #[test]
    fn the_fifth_session_closes_the_one_left_longest_ago_with_a_notice_the_next_key_clears() {
        let mut model = with_devices(&[
            "nobs-t-n1",
            "nobs-t-n2",
            "nobs-t-n3",
            "nobs-t-n4",
            "nobs-t-n5",
        ]);
        let mut ids = Vec::new();
        for _ in 0..4 {
            ids.push(opened_id(&ch(&mut model, 't')).unwrap());
            leave(&mut model);
            code(&mut model, KeyCode::Esc);
            ch(&mut model, 'j');
        }

        let commands = ch(&mut model, 't');

        let id = opened_id(&commands).unwrap();
        assert_eq!(commands.first(), Some(&Command::TermClose(ids[0])));
        assert_eq!(
            model.notice(),
            Some("closed the terminal session of nobs-t-n1: the limit of four")
        );
        assert_eq!(
            state_of(&model, "nobs-t-n1"),
            Some(State::Closed {
                why: Closed::Limit,
                up: 0
            })
        );
        assert_eq!(model.sessions.live().count(), 4);
        assert_eq!(
            ch(&mut model, 'x'),
            [Command::TermWrite {
                id,
                bytes: b"x".to_vec()
            }]
        );
        assert_eq!(model.notice(), None);
    }

    #[test]
    fn q_asks_only_with_a_session_open_y_closes_all_n_none() {
        let mut none = lab_devices_model();
        assert_eq!(ch(&mut none, 'q'), [Command::Quit]);

        let (mut one, id) = typing_in_srl1();
        leave(&mut one);
        assert_eq!(ch(&mut one, 'q'), []);
        assert_eq!(
            one.question().unwrap().text(),
            "1 terminal session is open: nobs-t-srl1\nquit and close them? y/n"
        );
        assert_eq!(ch(&mut one, 'n'), []);
        assert!(!one.quit());
        assert_eq!(state_of(&one, SRL1), Some(connecting(false)));
        ch(&mut one, 'q');
        assert_eq!(ch(&mut one, 'y'), [Command::TermClose(id), Command::Quit]);
        assert!(one.quit());

        let (mut two, first) = typing_in_srl1();
        leave(&mut two);
        code(&mut two, KeyCode::Esc);
        ch(&mut two, 'j');
        let second = opened_id(&ch(&mut two, 't')).unwrap();
        leave(&mut two);
        ch(&mut two, 'q');
        assert_eq!(
            two.question().unwrap().text(),
            "2 terminal sessions are open: nobs-t-srl1, nobs-t-srl2\nquit and close them? y/n"
        );
        assert_eq!(
            ch(&mut two, 'y'),
            [
                Command::TermClose(first),
                Command::TermClose(second),
                Command::Quit
            ]
        );

        let (mut ended, id) = typing_in_srl1();
        model_ends(&mut ended, id);
        assert_eq!(ch(&mut ended, 'q'), [Command::Quit]);

        let mut acting = lab_devices_model();
        ch(&mut acting, 'g');
        let id = opened_id(&ch(&mut acting, 't')).unwrap();
        leave(&mut acting);
        ch(&mut acting, 'q');
        assert_eq!(
            acting.question().unwrap().text(),
            "an action is running and 1 terminal session is open: nobs-t-srl1\nstop it, close them and quit? y/n"
        );
        assert_eq!(
            ch(&mut acting, 'y'),
            [Command::TermClose(id), Command::Stop]
        );
    }

    fn model_ends(model: &mut Model, id: u64) {
        model.apply(Update::TermEnded(id, 0));
    }

    #[test]
    fn ctrl_c_with_a_session_open_and_not_typed_in_closes_it_and_quits() {
        let (mut model, id) = typing_in_srl1();
        leave(&mut model);

        let commands = handle(&mut model, with(KeyCode::Char('c'), KeyModifiers::CONTROL));

        assert_eq!(commands, [Command::TermClose(id), Command::Quit]);
        assert!(model.quit());
    }

    #[test]
    fn c_closes_at_once_and_only_when_not_typing() {
        let (mut model, id) = typing_in_srl1();
        assert_eq!(
            ch(&mut model, 'c'),
            [Command::TermWrite {
                id,
                bytes: b"c".to_vec()
            }]
        );
        assert_eq!(state_of(&model, SRL1), Some(connecting(true)));
        leave(&mut model);

        assert_eq!(ch(&mut model, 'c'), [Command::TermClose(id)]);
        assert_eq!(model.question(), None);
        assert_eq!(
            state_of(&model, SRL1),
            Some(State::Closed {
                why: Closed::ByYou,
                up: 0
            })
        );
        model.apply(Update::TermEnded(id, 1));
        assert_eq!(state_of(&model, SRL1).unwrap().word(), "closed: by you");
        assert_eq!(ch(&mut model, 'c'), []);
    }

    #[test]
    fn t_on_a_closed_session_connects_again_with_a_cleared_screen() {
        let (mut model, old) = typing_in_srl1();
        model.apply(Update::TermOutput(old, b"nobs-t-old\r\n".to_vec()));
        model.apply(Update::TermEnded(old, 1));
        assert_eq!(state_of(&model, SRL1).unwrap().word(), "closed: exit 1");

        let new = opened_id(&ch(&mut model, 't')).unwrap();
        model.apply(Update::TermOutput(old, b"nobs-t-late".to_vec()));
        model.apply(Update::TermEnded(old, 0));

        assert_ne!(new, old);
        assert_eq!(state_of(&model, SRL1), Some(connecting(true)));
        let contents = model.drawn_session().unwrap().screen.screen().contents();
        assert!(!contents.contains("nobs-t-old"), "{contents:?}");
        assert!(!contents.contains("nobs-t-late"), "{contents:?}");
    }

    #[test]
    fn an_environment_has_no_terminal_tab_and_t_does_nothing() {
        let mut model = devices_model(environment_located("infrahub"));
        assert!(!model.device_tabs().contains(&Tab::Terminal));
        let before = terminal_snapshot(&model);
        assert_eq!(ch(&mut model, 't'), []);
        assert_eq!(model.notice(), Some(crate::actions::LAB_NODES));
        model.clear_notice();
        assert_eq!(terminal_snapshot(&model), before);

        code(&mut model, KeyCode::Enter);
        let before = terminal_snapshot(&model);
        assert_eq!(ch(&mut model, 't'), []);
        assert_eq!(model.notice(), Some(crate::actions::LAB_NODES));
        model.clear_notice();
        assert_eq!(terminal_snapshot(&model), before);
        assert!(model.sessions.live().next().is_none());
    }

    #[test]
    fn the_tab_runs_nobs_device_shell_in_the_lab_folder() {
        let mut model = lab_devices_model();
        let dir = model.located().unwrap().dir.clone();

        let commands = ch(&mut model, 't');

        let id = opened_id(&commands).unwrap();
        let args: Vec<OsString> = ["--environment".into(), dir.clone().into_os_string()]
            .into_iter()
            .chain(["device", "shell", "--yes", SRL1].map(OsString::from))
            .collect();
        assert_eq!(
            commands.last(),
            Some(&Command::TermOpen {
                id,
                program: PathBuf::from("/bin/nobs"),
                args,
                dir: dir.clone(),
                size: model.sessions.size(),
                login: Login::default(),
                allowed: granted(),
            })
        );
    }

    #[test]
    fn the_typed_login_reaches_the_open_of_the_terminal_and_no_argument() {
        let mut model = lab_model_finding(
            "book-lab",
            "book-lab/containerlab/lab_vars.yml",
            finding(None, None),
        );
        let terminals = FakeTerminals::default();
        let mut wires = BTreeMap::new();
        let (out, updates) = mpsc::channel();
        let login = Login {
            user: Some(USER.to_string()),
            password: Some(Password::new(SECRET.to_string())),
        };

        assert_eq!(ch(&mut model, 't'), []);
        typed(&mut model, USER);
        code(&mut model, KeyCode::Enter);
        typed(&mut model, SECRET);
        let commands = code(&mut model, KeyCode::Enter);
        let id = opened_id(&commands).unwrap();
        wire_up(&terminals, &mut wires, &out, commands);
        wire_up(&terminals, &mut wires, &out, ch(&mut model, 'x'));

        let calls = terminals.calls();
        let Some(Call::Open {
            login: given, args, ..
        }) = calls.first()
        else {
            panic!("{calls:?}");
        };
        assert_eq!(given, &login);
        assert!(args
            .iter()
            .all(|arg| arg != USER && arg != SECRET && !arg.to_string_lossy().contains(SECRET)));
        assert_eq!(calls.get(1), Some(&Call::Write(id, b"x".to_vec())));
        terminals
            .sender()
            .unwrap()
            .send(Update::TermOutput(id, b"$ ".to_vec()))
            .unwrap();
        model.apply(updates.recv().unwrap());
        assert_eq!(state_of(&model, SRL1), Some(State::Typing));

        leave(&mut model);
        code(&mut model, KeyCode::Esc);
        let fetch = ch(&mut model, 'g');
        assert!(
            matches!(fetch.first(), Some(Command::Run { login: kept, .. }) if *kept == login),
            "{fetch:?}"
        );
    }

    #[test]
    fn t_with_a_missing_login_asks_through_the_step_of_g_and_s_and_esc_opens_none() {
        let missing = || {
            lab_model_finding(
                "book-lab",
                "book-lab/containerlab/lab_vars.yml",
                finding(None, None),
            )
        };
        let mut fetch = missing();
        ch(&mut fetch, 'g');
        let mut model = missing();

        assert_eq!(ch(&mut model, 't'), []);
        assert!(matches!(model.login_entry(), Some(LoginEntry::User { .. })));
        assert_eq!(key_line(&model, 60), key_line(&fetch, 60));
        assert_eq!(code(&mut model, KeyCode::Esc), []);
        assert!(!model.typing());
        assert_eq!(state_of(&model, SRL1), None);
        assert_eq!(model.tab(), Tab::Overview);

        ch(&mut model, 't');
        typed(&mut model, USER);
        code(&mut model, KeyCode::Enter);
        assert!(matches!(
            model.login_entry(),
            Some(LoginEntry::Password { .. })
        ));
        typed(&mut model, SECRET);
        let commands = code(&mut model, KeyCode::Enter);

        assert!(opened_id(&commands).is_some(), "{commands:?}");
        assert_eq!(model.tab(), Tab::Terminal);
    }

    #[test]
    fn a_new_size_reaches_every_live_session_once() {
        let (mut model, first) = typing_in_srl1();
        leave(&mut model);
        code(&mut model, KeyCode::Esc);
        ch(&mut model, 'j');
        let second = opened_id(&ch(&mut model, 't')).unwrap();
        model.apply(Update::TermEnded(second, 0));
        let terminals = FakeTerminals::default();
        let mut wires = BTreeMap::new();
        let (out, _updates) = mpsc::channel();
        wire_up(
            &terminals,
            &mut wires,
            &out,
            vec![Command::TermOpen {
                id: first,
                program: PathBuf::from("/bin/nobs"),
                args: Vec::new(),
                dir: PathBuf::from("/"),
                size: (24, 80),
                login: Login::default(),
                allowed: granted(),
            }],
        );

        let commands = model.set_terminal_size((13, 78));
        wire_up(&terminals, &mut wires, &out, commands.clone());

        assert_eq!(
            commands,
            [Command::TermResize {
                id: first,
                size: (13, 78)
            }]
        );
        assert_eq!(
            terminals.calls().last(),
            Some(&Call::Resize(first, (13, 78)))
        );
        assert_eq!(model.set_terminal_size((13, 78)), []);
        for device in [SRL1, SRL2] {
            let session = model.sessions.of(device).unwrap();
            assert_eq!(session.screen.screen().size(), (13, 78), "{device}");
        }
        let close = vec![Command::TermClose(first)];
        wire_up(&terminals, &mut wires, &out, close);
        assert_eq!(terminals.calls().last(), Some(&Call::Close(first)));
    }

    #[test]
    fn esc_on_the_terminal_tab_goes_back_to_the_list_with_the_tab_open_before() {
        let mut model = lab_devices_model();
        code(&mut model, KeyCode::Enter);
        while model.tab() != Tab::Timeline {
            ch(&mut model, ']');
        }
        ch(&mut model, 't');
        leave(&mut model);
        assert_eq!((model.tab(), model.focus()), (Tab::Terminal, Focus::Tabs));

        let commands = code(&mut model, KeyCode::Esc);

        assert_eq!((model.tab(), model.focus()), (Tab::Timeline, Focus::List));
        assert_eq!(commands, [Command::OpenTab(Tab::Timeline)]);

        code(&mut model, KeyCode::Enter);
        while model.tab() != Tab::Terminal {
            ch(&mut model, ']');
        }
        code(&mut model, KeyCode::Esc);
        assert_eq!((model.tab(), model.focus()), (Tab::Logs, Focus::List));
    }

    #[test]
    fn the_terminal_is_live_only_while_shown_with_its_session_connecting_or_open() {
        let mut model = lab_devices_model();
        assert!(!model.terminal_live());
        let id = opened_id(&ch(&mut model, 't')).unwrap();
        assert!(model.terminal_live());
        leave(&mut model);
        assert!(model.terminal_live());
        code(&mut model, KeyCode::Esc);
        assert!(!model.terminal_live());
        ch(&mut model, 't');
        model.apply(Update::TermEnded(id, 0));
        assert!(!model.terminal_live());
    }
}
