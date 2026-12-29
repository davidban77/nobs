use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use nobs_core::alertmanager::Alertmanager;
use nobs_core::compose::Compose;
use nobs_core::device;
use nobs_core::intended::intended;
use nobs_core::lab;
use nobs_core::locate::Nodes;
use nobs_core::loki::{rca_selector, Loki};
use nobs_core::names::Names;
use nobs_core::prefect::Prefect;
use nobs_core::project;
use nobs_core::prometheus::{self, Prometheus};
use nobs_core::runner::{Output, Runner};
use nobs_core::sonda::Sonda;
use nobs_core::sot::SourceOfTruth;
use nobs_core::status::{self, Service, State, Urls, SERVICES};

use crate::book;
use crate::data;
use crate::history::{since_1970, window_start, Key, Points, Series};
use crate::shell::{
    env_value, external, sonda_url, watched, Command, Health, SondaTarget, Stack, StackKind, Start,
    Tab, Update, DOCKER_LOGS, EXTERNAL, WINDOW_MINUTES,
};

pub(crate) const PS_PERIOD: Duration = Duration::from_secs(2);
const HEALTH_PERIOD: Duration = Duration::from_secs(5);
const LOGS_PERIOD: Duration = Duration::from_secs(2);
const SOT_PERIOD: Duration = Duration::from_secs(10);
const METRICS_PERIOD: Duration = Duration::from_secs(2);
const ALERTS_PERIOD: Duration = Duration::from_secs(2);
const DEVICE_LOGS_PERIOD: Duration = Duration::from_secs(2);
const FLOWS_PERIOD: Duration = Duration::from_secs(5);
const NODES_PERIOD: Duration = Duration::from_secs(5);
const FILES_PERIOD: Duration = Duration::from_secs(5);
const HISTORY_PERIOD: Duration = Duration::from_secs(15);
const DEVICE_LOG_LIMIT: u64 = 200;
const FLOW_RUN_LIMIT: u64 = 100;
const FORWARD_WAIT: Duration = Duration::from_millis(50);
const SONDA_KEY_ENV: &str = "SONDA_API_KEY";

struct Source {
    commands: Sender<Command>,
}

pub struct Pollers {
    ps: Source,
    health: Source,
    logs: Source,
    sonda: Source,
    sot: Option<Source>,
    prometheus: Option<Source>,
    alertmanager: Option<Source>,
    loki: Option<Source>,
    prefect: Option<Source>,
    history: Option<Source>,
    nodes: Option<Source>,
    files: Option<Source>,
    intended: Option<Source>,
}

pub struct LabFiles {
    pub dir: PathBuf,
    pub topology: PathBuf,
    pub project: Option<PathBuf>,
    pub source: Result<Arc<dyn SourceOfTruth>, String>,
}

impl LabFiles {
    pub fn of(start: &Start) -> Option<LabFiles> {
        let lab = start.lab.as_ref()?;
        let nodes = start.nodes?;
        Some(LabFiles {
            dir: lab.dir.clone(),
            topology: start.topology.clone()?,
            project: (nodes == Nodes::Project).then(|| lab.dir.clone()),
            source: start.source.clone().ok_or_else(|| {
                start
                    .source_error
                    .clone()
                    .expect("a start with a lab has a source or the error that opening it gave")
            }),
        })
    }
}

enum Wake {
    Command(Command),
    Timeout,
    Stop,
}

struct Guard {
    source: &'static str,
    updates: Sender<Update>,
    armed: bool,
}

impl Guard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.updates.send(Update::Stopped(self.source.to_string()));
        }
    }
}

struct Tail {
    stack: usize,
    service: String,
    compose: Compose,
    last: Option<String>,
    following: bool,
}

impl Pollers {
    pub fn start(
        runner: Arc<dyn Runner + Send + Sync>,
        stacks: Vec<Stack>,
        selected: usize,
        sonda: SondaTarget,
        source: Option<(Arc<dyn SourceOfTruth>, Option<Service>)>,
        urls: Option<(Urls, Names)>,
        lab: Option<LabFiles>,
    ) -> (Pollers, Receiver<Update>) {
        let (updates, out) = mpsc::channel();
        let stacks: Arc<[Stack]> = stacks.into();
        let nodes = lab.as_ref().map(|lab| {
            let (runner, topology) = (Arc::clone(&runner), lab.topology.clone());
            spawn("nodes", &updates, move |inbox, out| {
                every(NODES_PERIOD, false, inbox, out, || {
                    Update::Nodes(nodes(runner.as_ref(), &topology))
                })
            })
        });
        let files = lab.as_ref().and_then(|lab| lab.project.clone()).map(|dir| {
            spawn("files", &updates, move |inbox, out| {
                every(FILES_PERIOD, false, inbox, out, || {
                    Update::Files(project::rendered(&dir))
                })
            })
        });
        let intended = lab.map(|lab| {
            spawn("intended", &updates, move |inbox, out| {
                every(FILES_PERIOD, false, inbox, out, || intended_texts(&lab))
            })
        });
        let ps = {
            let (runner, stacks) = (Arc::clone(&runner), Arc::clone(&stacks));
            let server = sonda.server.clone();
            spawn("ps", &updates, move |inbox, out| {
                ps(runner.as_ref(), &stacks, server.as_deref(), inbox, out)
            })
        };
        let health = {
            let stacks = Arc::clone(&stacks);
            let server = sonda.server.clone();
            spawn("health", &updates, move |inbox, out| {
                health(&stacks, selected, server.as_deref(), inbox, out)
            })
        };
        let logs = {
            let stacks = Arc::clone(&stacks);
            spawn(DOCKER_LOGS, &updates, move |inbox, out| {
                logs(runner.as_ref(), &stacks, inbox, out)
            })
        };
        let sonda = spawn(
            status::row(Service::Sonda).word,
            &updates,
            move |inbox, out| forward_sonda(&stacks, selected, &sonda, inbox, out),
        );
        let alertmanager = urls.as_ref().map(|(urls, _)| {
            let client = Alertmanager::new(&urls.alertmanager);
            spawn(
                status::row(Service::Alerts).word,
                &updates,
                move |inbox, out| {
                    let mut versioned = false;
                    every(ALERTS_PERIOD, true, inbox, out, || {
                        let silences = client.silences().map_err(|error| error.to_string());
                        let _ = out.send(Update::Silences(silences));
                        let alerts = client.alerts(true, true).map_err(|error| error.to_string());
                        if alerts.is_ok() {
                            version_once(&mut versioned, Service::Alerts, out, || {
                                client.version().ok()
                            });
                        }
                        Update::Alerts(alerts)
                    })
                },
            )
        });
        let with_source = urls.as_ref().zip(source);
        let sot = with_source.as_ref().map(|(_, (source, source_service))| {
            let (source, source_service) = (Arc::clone(source), *source_service);
            spawn(
                status::row(Service::Sot).word,
                &updates,
                move |inbox, out| {
                    every(SOT_PERIOD, source_service.is_some(), inbox, out, || {
                        Update::Devices(source.devices().map_err(|error| error.to_string()))
                    })
                },
            )
        });
        let prometheus = with_source.as_ref().map(|((urls, names), _)| {
            let client = Prometheus::new(&urls.prometheus);
            let query = names.selector();
            spawn(
                status::row(Service::Metrics).word,
                &updates,
                move |inbox, out| {
                    let mut versioned = false;
                    every(METRICS_PERIOD, true, inbox, out, || {
                        let samples = client.samples(&query).map_err(|error| error.to_string());
                        if samples.is_ok() {
                            version_once(&mut versioned, Service::Metrics, out, || {
                                client.version().ok()
                            });
                        }
                        Update::Metrics(samples)
                    })
                },
            )
        });
        let loki = with_source.as_ref().map(|((urls, names), _)| {
            let client = Loki::new(&urls.loki);
            let device = names.device.clone();
            spawn(
                status::row(Service::Logs).word,
                &updates,
                move |inbox, out| device_logs(&client, &device, inbox, out),
            )
        });
        let history = with_source.as_ref().map(|((urls, names), _)| {
            let (prometheus, loki) = (Prometheus::new(&urls.prometheus), Loki::new(&urls.loki));
            let names = names.clone();
            spawn("history", &updates, move |inbox, out| {
                history(&prometheus, &loki, &names, inbox, out)
            })
        });
        let prefect = with_source.as_ref().map(|((urls, _), _)| {
            let client = Prefect::new(&urls.prefect);
            spawn(
                status::row(Service::Flows).word,
                &updates,
                move |inbox, out| flows(&client, inbox, out),
            )
        });
        (
            Pollers {
                ps,
                health,
                logs,
                sonda,
                sot,
                prometheus,
                alertmanager,
                loki,
                prefect,
                history,
                nodes,
                files,
                intended,
            },
            out,
        )
    }

    pub fn send(&self, command: Command) {
        let (services, devices): (&[&Source], &[&Option<Source>]) = match command {
            Command::Quit | Command::Refresh | Command::AskSudo(_) => (
                &[&self.ps, &self.health, &self.logs, &self.sonda],
                &[
                    &self.sot,
                    &self.prometheus,
                    &self.alertmanager,
                    &self.loki,
                    &self.prefect,
                    &self.history,
                    &self.nodes,
                    &self.files,
                    &self.intended,
                ],
            ),
            Command::SelectStack(_) => (&[&self.health, &self.sonda], &[]),
            Command::Depends(_) => (&[&self.ps], &[]),
            Command::OpenLogs { .. } | Command::CloseLogs => (&[&self.logs], &[]),
            Command::Follow(_) => (&[&self.logs], &[]),
            Command::FollowDevice(_) | Command::FollowLab(_) => (&[], &[&self.loki]),
            Command::Sonda(_) => (&[&self.sonda], &[]),
            Command::SelectDevice(_) | Command::OpenTab(_) => (&[], &[&self.loki, &self.prefect]),
            Command::Window(_) => (&[], &[&self.loki, &self.prefect, &self.history]),
            Command::Run { .. }
            | Command::Stop
            | Command::TermOpen { .. }
            | Command::TermWrite { .. }
            | Command::TermResize { .. }
            | Command::TermClose(_)
            | Command::Collect(_) => (&[], &[]),
            Command::Ask(service, _) => match service {
                Service::Metrics => (&[&self.health], &[&self.prometheus, &self.history]),
                Service::Logs => (&[&self.health], &[&self.loki, &self.history]),
                Service::Alerts => (&[&self.health], &[&self.alertmanager]),
                Service::Flows => (&[&self.health], &[&self.prefect]),
                Service::Sot => (&[&self.health], &[&self.sot]),
                Service::Sonda => (&[&self.health, &self.sonda], &[]),
                Service::Grafana => (&[&self.health], &[]),
            },
        };
        for source in services
            .iter()
            .copied()
            .chain(devices.iter().copied().flatten())
        {
            let _ = source.commands.send(command.clone());
        }
    }
}

fn spawn(
    name: &'static str,
    updates: &Sender<Update>,
    work: impl FnOnce(&Receiver<Command>, &Sender<Update>) -> bool + Send + 'static,
) -> Source {
    let (commands, inbox) = mpsc::channel();
    let mut guard = Guard {
        source: name,
        updates: updates.clone(),
        armed: true,
    };
    thread::spawn(move || {
        if work(&inbox, &guard.updates) {
            guard.disarm();
        }
    });
    Source { commands }
}

fn wait(inbox: &Receiver<Command>, until: Option<Instant>) -> Wake {
    wake(inbox, data::receive(inbox, until))
}

fn wake(inbox: &Receiver<Command>, received: Result<Command, RecvTimeoutError>) -> Wake {
    match received {
        Ok(Command::AskSudo(_)) => wait(inbox, None),
        Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => Wake::Stop,
        Ok(command) => Wake::Command(command),
        Err(RecvTimeoutError::Timeout) => Wake::Timeout,
    }
}

fn ps(
    runner: &dyn Runner,
    stacks: &[Stack],
    server: Option<&str>,
    inbox: &Receiver<Command>,
    out: &Sender<Update>,
) -> bool {
    loop {
        for (index, stack) in stacks
            .iter()
            .enumerate()
            .filter(|(_, stack)| watched(stack))
        {
            let (defined, listed) = if external(stack) {
                (Ok(Vec::new()), Ok(external_rows(stack, server)))
            } else if stack.compose.is_file() {
                (defined(runner, stack), services(runner, stack))
            } else {
                (Ok(Vec::new()), Ok(Vec::new()))
            };
            if out.send(Update::Services(index, defined, listed)).is_err() {
                return true;
            }
        }
        let next = Instant::now() + PS_PERIOD;
        loop {
            match wait(inbox, Some(next)) {
                Wake::Stop => return true,
                Wake::Timeout | Wake::Command(Command::Refresh) => break,
                Wake::Command(Command::Depends(index)) => {
                    let stack = stacks.get(index);
                    let composed =
                        stack.filter(|stack| !external(stack) && stack.compose.is_file());
                    if let Some(stack) = composed {
                        let needs = depends(runner, stack);
                        if out.send(Update::Depends(index, needs)).is_err() {
                            return true;
                        }
                    }
                }
                Wake::Command(_) => {}
            }
        }
    }
}

fn health(
    stacks: &[Stack],
    mut selected: usize,
    server: Option<&str>,
    inbox: &Receiver<Command>,
    out: &Sender<Update>,
) -> bool {
    let mut asked: Vec<Service> = Vec::new();
    let mut next = None;
    loop {
        match wait(inbox, next) {
            Wake::Stop => return true,
            Wake::Timeout | Wake::Command(Command::Refresh) => {}
            Wake::Command(Command::SelectStack(index)) => selected = index,
            Wake::Command(Command::Ask(service, on)) => {
                asked.retain(|held| *held != service);
                if on {
                    asked.push(service);
                }
                next = Some(Instant::now());
                continue;
            }
            Wake::Command(_) => continue,
        }
        if asked.is_empty() {
            next = None;
            continue;
        }
        if let Some(stack) = stacks.get(selected).filter(|stack| stack.refused.is_none()) {
            if out
                .send(Update::Health(selected, probe(stack, server, &asked)))
                .is_err()
            {
                return true;
            }
        }
        next = Some(Instant::now() + HEALTH_PERIOD);
    }
}

fn logs(
    runner: &dyn Runner,
    stacks: &[Stack],
    inbox: &Receiver<Command>,
    out: &Sender<Update>,
) -> bool {
    let mut tail: Option<Tail> = None;
    let mut next = None;
    loop {
        let polling = match wait(inbox, next) {
            Wake::Stop => return true,
            Wake::Timeout => true,
            Wake::Command(Command::OpenLogs { stack, service }) => {
                tail = stacks.get(stack).map(|found| Tail {
                    stack,
                    service,
                    compose: compose_of(found),
                    last: None,
                    following: true,
                });
                tail.is_some()
            }
            Wake::Command(Command::Follow(on)) => match tail.as_mut() {
                Some(tail) => {
                    tail.following = on;
                    on
                }
                None => false,
            },
            Wake::Command(Command::CloseLogs) => {
                tail = None;
                false
            }
            Wake::Command(Command::Refresh) => tail.as_ref().is_some_and(|tail| tail.following),
            Wake::Command(_) => continue,
        };
        let Some(current) = tail.as_mut().filter(|_| polling) else {
            next = None;
            continue;
        };
        let update = Update::Logs(
            current.stack,
            current.service.clone(),
            fetch(runner, current),
        );
        if out.send(update).is_err() {
            return true;
        }
        next = Some(Instant::now() + LOGS_PERIOD);
    }
}

fn every(
    period: Duration,
    gated: bool,
    inbox: &Receiver<Command>,
    out: &Sender<Update>,
    mut poll: impl FnMut() -> Update,
) -> bool {
    let mut asked = !gated;
    let mut next = asked.then(Instant::now);
    loop {
        match wait(inbox, next) {
            Wake::Stop => return true,
            Wake::Timeout | Wake::Command(Command::Refresh) => {}
            Wake::Command(Command::Ask(_, on)) if gated => asked = on,
            Wake::Command(_) => continue,
        }
        if !asked {
            next = None;
            continue;
        }
        if out.send(poll()).is_err() {
            return true;
        }
        next = Some(Instant::now() + period);
    }
}

fn version_once(
    versioned: &mut bool,
    service: Service,
    out: &Sender<Update>,
    ask: impl FnOnce() -> Option<String>,
) {
    if *versioned {
        return;
    }
    if let Some(version) = ask() {
        *versioned = true;
        let _ = out.send(Update::Version(service, version));
    }
}

fn device_logs(
    client: &Loki,
    label: &str,
    inbox: &Receiver<Command>,
    out: &Sender<Update>,
) -> bool {
    let mut versioned = false;
    let mut device: Option<String> = None;
    let mut tab = Tab::Overview;
    let mut window = WINDOW_MINUTES;
    let mut following = true;
    let mut lab = false;
    let mut asked = false;
    let mut next = None;
    loop {
        let polling = match wait(inbox, next) {
            Wake::Stop => return true,
            Wake::Timeout | Wake::Command(Command::Refresh) => true,
            Wake::Command(Command::Ask(_, on)) => {
                asked = on;
                on
            }
            Wake::Command(Command::FollowLab(on)) => {
                lab = on;
                on
            }
            Wake::Command(Command::SelectDevice(name)) => {
                device = Some(name);
                true
            }
            Wake::Command(Command::OpenTab(opened)) => {
                tab = opened;
                true
            }
            Wake::Command(Command::Window(minutes)) => {
                window = minutes;
                true
            }
            Wake::Command(Command::FollowDevice(on)) => {
                following = on;
                on
            }
            Wake::Command(_) => continue,
        };
        let wanted = tab == Tab::Timeline || (tab == Tab::Logs && following);
        let named = device.as_deref().filter(|_| asked && wanted);
        let lab_wanted = lab && asked;
        if named.is_none() && !lab_wanted {
            next = None;
            continue;
        }
        if !polling {
            continue;
        }
        let now = SystemTime::now();
        if let Some(name) = named {
            let lines = client
                .query_range(
                    &format!(r#"{{{label}="{name}", ai_rca!="true"}}"#),
                    window,
                    DEVICE_LOG_LIMIT,
                    now,
                )
                .map_err(|error| error.to_string());
            if lines.is_ok() {
                version_once(&mut versioned, Service::Logs, out, || client.version().ok());
            }
            if out
                .send(Update::DeviceLogs(name.to_string(), lines))
                .is_err()
            {
                return true;
            }
            if tab == Tab::Timeline {
                let rcas = client
                    .query_range(&rca_selector(Some(name)), window, DEVICE_LOG_LIMIT, now)
                    .map_err(|error| error.to_string());
                if out.send(Update::Rcas(name.to_string(), rcas)).is_err() {
                    return true;
                }
            }
        }
        if lab_wanted {
            let lines = client
                .query_range_labelled(
                    &format!(r#"{{{label}=~".+", ai_rca!="true"}}"#),
                    window,
                    DEVICE_LOG_LIMIT,
                    now,
                )
                .map_err(|error| error.to_string());
            if lines.is_ok() {
                version_once(&mut versioned, Service::Logs, out, || client.version().ok());
            }
            if out.send(Update::LabLogs(lines)).is_err() {
                return true;
            }
        }
        next = Some(Instant::now() + DEVICE_LOGS_PERIOD);
    }
}

fn flows(client: &Prefect, inbox: &Receiver<Command>, out: &Sender<Update>) -> bool {
    let mut timeline = false;
    let mut asked = false;
    let mut next = None;
    loop {
        let polling = match wait(inbox, next) {
            Wake::Stop => return true,
            Wake::Timeout | Wake::Command(Command::Refresh) => true,
            Wake::Command(Command::OpenTab(opened)) => {
                timeline = opened == Tab::Timeline;
                true
            }
            Wake::Command(Command::Ask(_, on)) => {
                asked = on;
                on
            }
            Wake::Command(_) => continue,
        };
        if !(polling && asked && timeline) {
            next = None;
            continue;
        }
        let runs = client
            .flow_runs(FLOW_RUN_LIMIT)
            .map_err(|error| error.to_string());
        if out.send(Update::FlowRuns(runs)).is_err() {
            return true;
        }
        next = Some(Instant::now() + FLOWS_PERIOD);
    }
}

fn history(
    prometheus: &Prometheus,
    loki: &Loki,
    names: &Names,
    inbox: &Receiver<Command>,
    out: &Sender<Update>,
) -> bool {
    let mut window = WINDOW_MINUTES;
    let (mut metrics, mut logs) = (false, false);
    let mut next = None;
    loop {
        match wait(inbox, next) {
            Wake::Stop => return true,
            Wake::Timeout | Wake::Command(Command::Refresh) => {}
            Wake::Command(Command::Window(minutes)) => window = minutes,
            Wake::Command(Command::Ask(Service::Metrics, on)) => metrics = on,
            Wake::Command(Command::Ask(Service::Logs, on)) => logs = on,
            Wake::Command(_) => continue,
        }
        if !(metrics || logs) {
            next = None;
            continue;
        }
        let now = since_1970(SystemTime::now());
        let answers = ranges(
            metrics.then_some(prometheus),
            logs.then_some(loki),
            names,
            window,
            now,
        );
        if out.send(Update::History(answers)).is_err() {
            return true;
        }
        next = Some(Instant::now() + HISTORY_PERIOD);
    }
}

fn ranges(
    prometheus: Option<&Prometheus>,
    loki: Option<&Loki>,
    names: &Names,
    window: u64,
    now: i64,
) -> Result<Vec<(Key, Points)>, String> {
    let span = window.saturating_mul(60);
    let start = window_start(now, window);
    let step = (span / 60).max(15);
    let rate = step.max(60);
    let device = &names.device;
    let up = |metric: &str, good: f64| format!("sum by ({device}) ({metric} == bool {good})");
    let traffic = |metric: &str| format!("sum by ({device}) (rate({metric}[{rate}s])) * 8");
    let mut asked: Vec<(Series, bool, String)> = vec![
        (
            Series::InterfacesUp,
            true,
            up(&names.interface_state, names.interface_up),
        ),
        (Series::TrafficIn, true, traffic(&names.traffic_in)),
        (Series::TrafficOut, true, traffic(&names.traffic_out)),
    ];
    asked.extend(names.kinds().iter().map(|kind| {
        (
            Series::Good(*kind),
            true,
            up(names.metric(*kind), names.good(*kind)),
        )
    }));
    asked.extend([
        (
            Series::Firing,
            false,
            format!(
                r#"count({}{{alertstate="firing"}}) or vector(0)"#,
                names.alerts
            ),
        ),
        (
            Series::TimeSeries,
            false,
            format!(r#"count({{{device}=~".+"}})"#),
        ),
    ]);
    let mut answers: Vec<(Series, bool, Result<Vec<prometheus::Series>, String>)> = prometheus
        .into_iter()
        .flat_map(|client| {
            asked.iter().map(move |(series, per_device, query)| {
                let answer = client.range(query, start, now, step);
                (
                    *series,
                    *per_device,
                    answer.map_err(|error| error.to_string()),
                )
            })
        })
        .collect();
    if let Some(client) = loki {
        let query = format!(r#"sum(count_over_time({{{device}=~".+", ai_rca!="true"}}[{step}s]))"#);
        let answer = client.metric_range(&query, start, now, step);
        answers.push((
            Series::LogLines,
            false,
            answer.map_err(|error| error.to_string()),
        ));
    }
    let mut keyed = Vec::new();
    let (mut answered, mut failed) = (false, None);
    let steps: Vec<i64> = (start..=now).step_by(step as usize).collect();
    for (series, per_device, answer) in answers {
        answered |= answer.is_ok();
        match answer {
            Ok(found) if !per_device => {
                let points = found.into_iter().flat_map(|found| found.points).collect();
                let points = if series == Series::TimeSeries {
                    points
                } else {
                    zero_filled(points, &steps)
                };
                keyed.push((Key::Environment(series), points));
            }
            Ok(found) => keyed.extend(found.into_iter().filter_map(|found| {
                let key = Key::Device(found.labels.get(device)?.clone(), series);
                Some((key, found.points))
            })),
            Err(error) => failed = failed.or(Some(error)),
        }
    }
    match failed {
        Some(error) if !answered => Err(error),
        _ => Ok(keyed),
    }
}

fn zero_filled(mut points: Points, steps: &[i64]) -> Points {
    let missing: Vec<(i64, f64)> = steps
        .iter()
        .filter(|at| !points.iter().any(|(held, _)| held == *at))
        .map(|at| (*at, 0.0))
        .collect();
    points.extend(missing);
    points.sort_by_key(|(at, _)| *at);
    points
}

fn forward_sonda(
    stacks: &[Stack],
    mut selected: usize,
    target: &SondaTarget,
    inbox: &Receiver<Command>,
    out: &Sender<Update>,
) -> bool {
    let mut sonda: Option<(data::Poller, Receiver<data::Update>, Receiver<data::Note>)> = None;
    loop {
        let until = sonda.is_some().then(|| Instant::now() + FORWARD_WAIT);
        let received = data::receive(inbox, until);
        if let (Ok(Command::AskSudo(_)), Some((poller, ..))) = (&received, &sonda) {
            poller.send(data::Command::Pause);
        }
        match wake(inbox, received) {
            Wake::Stop => {
                if let Some((poller, ..)) = &sonda {
                    poller.send(data::Command::Stop);
                }
                return true;
            }
            Wake::Timeout => {}
            Wake::Command(Command::Sonda(command)) => {
                if let Some((poller, ..)) = &sonda {
                    poller.send(command);
                }
            }
            Wake::Command(Command::Refresh) => {
                if let Some((poller, ..)) = &sonda {
                    poller.send(data::Command::Refresh);
                }
            }
            Wake::Command(Command::SelectStack(index)) => {
                selected = index;
                if let Some((poller, ..)) = sonda.take() {
                    poller.send(data::Command::Stop);
                    sonda = Some(start_sonda(stacks, selected, target));
                }
            }
            Wake::Command(Command::Ask(_, on)) => {
                if let Some((poller, ..)) = sonda.take() {
                    poller.send(data::Command::Stop);
                }
                sonda = on.then(|| start_sonda(stacks, selected, target));
            }
            Wake::Command(_) => {}
        }
        let Some((_, updates, notes)) = &sonda else {
            continue;
        };
        loop {
            match updates.try_recv() {
                Ok(update) => {
                    if out.send(Update::Sonda(update)).is_err() {
                        return true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        for note in notes.try_iter() {
            if out.send(Update::Note(note)).is_err() {
                return true;
            }
        }
    }
}

fn start_sonda(
    stacks: &[Stack],
    index: usize,
    target: &SondaTarget,
) -> (data::Poller, Receiver<data::Update>, Receiver<data::Note>) {
    let stack = stacks.get(index);
    let key = target.api_key.clone().or_else(|| {
        stack
            .and_then(|stack| env_value(&stack.env, SONDA_KEY_ENV))
            .map(str::to_string)
    });
    let client = Sonda::new(sonda_url(target.server.as_deref(), stack)).api_key(key);
    data::Poller::start(client, crate::PERIOD)
}

fn compose_of(stack: &Stack) -> Compose {
    let compose = Compose::new(stack.compose.clone());
    match &stack.project {
        Some(project) => compose.project(project.clone()),
        None => compose,
    }
}

fn defined(runner: &dyn Runner, stack: &Stack) -> Result<Vec<String>, String> {
    let args = compose_of(stack).config_services_args();
    answer(runner.output(Compose::PROGRAM, &args), |stdout| {
        Ok(lab::defined_services(stdout))
    })
}

fn depends(runner: &dyn Runner, stack: &Stack) -> Result<BTreeMap<String, Vec<String>>, String> {
    let args = compose_of(stack).config_json_args();
    answer(runner.output(Compose::PROGRAM, &args), lab::depends_on)
}

fn services(runner: &dyn Runner, stack: &Stack) -> Result<Vec<lab::Service>, String> {
    let mut args = compose_of(stack).ps_args(&[]);
    if stack.kind == StackKind::BookLab {
        args.push(OsString::from("--orphans=false"));
    }
    args.extend(["--format", "json"].map(OsString::from));
    answer(runner.output(Compose::PROGRAM, &args), |stdout| {
        lab::services(stdout).map_err(|error| format!("cannot read ps output: {error}"))
    })
}

fn nodes(runner: &dyn Runner, topology: &Path) -> Result<Vec<book::NodeRow>, String> {
    let text = match fs::read_to_string(topology) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("cannot read {}: {error}", topology.display())),
    };
    let nodes = lab::topology_nodes(&text)?;
    let args = ["ps", "-a", "--format", "{{.Names}}\t{{.State}}"].map(OsString::from);
    answer(runner.output(Compose::PROGRAM, &args), |stdout| {
        Ok(book::node_rows(&nodes, &book::container_states(stdout)))
    })
}

fn intended_texts(files: &LabFiles) -> Update {
    let nodes = fs::read_to_string(&files.topology)
        .ok()
        .and_then(|text| lab::topology_nodes(&text).ok())
        .unwrap_or_default();
    Update::Intended(
        nodes
            .into_iter()
            .map(|node| {
                let source = files.source.as_deref().map_err(String::clone);
                let text = intended(&files.dir, &node.name, &node.kind, source);
                let syntax = device::driver(&node.kind).ok().map(|driver| driver.syntax);
                (node.name, text, syntax)
            })
            .collect(),
    )
}

fn fetch(runner: &dyn Runner, tail: &mut Tail) -> Result<Vec<String>, String> {
    let args = tail
        .compose
        .logs_poll_args(&tail.service, tail.last.as_deref());
    let lines = answer(runner.output(Compose::PROGRAM, &args), |stdout| {
        Ok(stdout.lines().map(str::to_string).collect::<Vec<_>>())
    })?;
    let fresh: Vec<String> = lines
        .into_iter()
        .filter(|line| {
            tail.last
                .as_deref()
                .is_none_or(|last| first_word(line) != last)
        })
        .collect();
    if let Some(line) = fresh.last() {
        tail.last = Some(first_word(line).to_string());
    }
    Ok(fresh)
}

fn first_word(line: &str) -> &str {
    line.split_once(' ').map_or(line, |(word, _)| word)
}

fn answer<T>(
    output: io::Result<Output>,
    parse: impl FnOnce(&str) -> Result<T, String>,
) -> Result<T, String> {
    let output = output.map_err(|error| format!("cannot run docker: {error}"))?;
    if output.code == 0 {
        return parse(&output.stdout);
    }
    Err(output
        .stderr
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map_or_else(|| format!("exit {}", output.code), str::to_string))
}

fn stack_urls(stack: &Stack, server: Option<&str>, shell: &dyn Fn(&str) -> Option<String>) -> Urls {
    let file = |name: &str| env_value(&stack.env, name).map(str::to_string);
    Urls {
        sonda: sonda_url(server, Some(stack)),
        ..Urls::from_lookup(&[shell, &file])
    }
}

fn external_rows(stack: &Stack, server: Option<&str>) -> Vec<lab::Service> {
    let urls = stack_urls(stack, server, &|name| std::env::var(name).ok());
    SERVICES
        .iter()
        .zip(status::targets(&urls))
        .map(|(row, target)| lab::Service {
            name: row.compose.to_string(),
            state: EXTERNAL.to_string(),
            health: String::new(),
            port: address_port(&target.base),
            age: None,
            image: None,
            exit_code: None,
            status: None,
            publishers: Vec::new(),
        })
        .collect()
}

fn address_port(address: &str) -> Option<String> {
    let address = status::without_login(address);
    let host = address.split("://").last()?.split('/').next()?;
    let (_, port) = host.rsplit_once(':')?;
    port.parse::<u16>().ok().map(|port| port.to_string())
}

fn probe(stack: &Stack, server: Option<&str>, asked: &[Service]) -> Vec<Health> {
    let urls = stack_urls(stack, server, &|name| std::env::var(name).ok());
    SERVICES
        .iter()
        .zip(status::targets(&urls))
        .filter(|(row, _)| asked.contains(&row.service))
        .map(|(row, target)| Health {
            service: row.compose.to_string(),
            state: match status::probe(&target).state {
                State::Ok => "ok".to_string(),
                State::Http(code) => format!("http {code}"),
                State::Down(_) => "down".to_string(),
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use nobs_core::locate::{Kind, Located};

    use super::*;
    use nobs_core::environment::Host;

    use crate::shell::tests::{
        environment_located, environment_source, fixture, refused_stack, stack, start,
    };
    use crate::tests::scripted;

    fn lab_start(nodes: Option<Nodes>, topology: Option<PathBuf>) -> Start {
        Start {
            lab: Some(Located {
                dir: PathBuf::from("/lab"),
                kind: Kind::LabcliLab,
            }),
            nodes,
            topology,
            source_error: Some("refused".to_string()),
            ..start(Vec::new())
        }
    }

    #[test]
    fn an_external_stack_lists_each_service_of_the_status_table_with_the_port_of_its_address() {
        let mut environment = environment_located("infrahub").environment();
        environment.services.host = Host::External;
        let stack = Stack {
            environment: Some(environment),
            ..stack("ext", &[])
        };

        let rows = external_rows(&stack, Some("http://sonda.example:8085"));

        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        let compose: Vec<&str> = SERVICES.iter().map(|row| row.compose).collect();
        assert_eq!(names, compose);
        assert!(rows.iter().all(|row| row.state == EXTERNAL));
        let sonda = rows.iter().find(|row| row.name == "sonda-server").unwrap();
        assert_eq!(sonda.port.as_deref(), Some("8085"));
    }

    #[test]
    fn a_refused_row_is_never_polled() {
        let composed = |stack| Stack {
            compose: fixture("env-one/docker-compose.yml"),
            ..stack
        };
        let stacks = [refused_stack("old-lab"), stack("packt", &[])].map(composed);
        let runner = scripted(Vec::new());
        let (commands, inbox) = mpsc::channel();
        let (out, updates) = mpsc::channel();
        commands.send(Command::Quit).unwrap();

        assert!(ps(runner.as_ref(), &stacks, None, &inbox, &out));

        let answered: Vec<usize> = updates
            .try_iter()
            .map(|update| match update {
                Update::Services(index, ..) => index,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(answered, [1]);
        let calls = runner.calls();
        assert_eq!(calls.len(), 2);
        assert!(
            calls
                .iter()
                .all(|(_, args)| args.contains(&OsString::from("packt"))),
            "{calls:?}"
        );
    }

    #[test]
    fn a_refused_row_is_never_asked_for_its_health() {
        let stacks = [refused_stack("old-lab"), stack("packt", &[])];
        let (commands, inbox) = mpsc::channel();
        let (out, updates) = mpsc::channel();
        for command in [
            Command::Ask(Service::Sonda, true),
            Command::Refresh,
            Command::SelectStack(1),
            Command::Quit,
        ] {
            commands.send(command).unwrap();
        }

        assert!(health(&stacks, 0, Some("http://127.0.0.1:1"), &inbox, &out));

        let answered: Vec<usize> = updates
            .try_iter()
            .map(|update| match update {
                Update::Health(index, _) => index,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(answered, [1]);
    }

    #[test]
    fn the_port_of_an_address_is_the_number_after_the_host() {
        assert_eq!(
            address_port("http://localhost:9090/").as_deref(),
            Some("9090")
        );
        assert_eq!(address_port("http://[::1]:3100").as_deref(), Some("3100"));
        assert_eq!(address_port("https://grafana.example/"), None);
    }

    #[test]
    fn the_port_of_an_address_is_never_a_part_of_its_login() {
        let cases = [
            ("http://nobs-t-x:12/nobs-t-not-a-secret@host", None),
            (
                "http://nobs-t-x:nobs-t-not/-a-secret@host:8080/x",
                Some("8080"),
            ),
            (
                "http://nobs-t-x:nobs-t-not?-a-secret@host:8080/x",
                Some("8080"),
            ),
            (
                "http://nobs-t-x:nobs-t-not#-a-secret@host:8080/x",
                Some("8080"),
            ),
            ("http://nobs-t-x:nobs-t-not@-a/-secret@host/x", None),
            ("http://nobs-t-x:nobs-t-not@-a:12/-secret@host", None),
            ("http://nobs-t/-x:nobs-t-not-a-secret@host", None),
            ("nobs-t-x:nobs-t-not://-a-secret@host", None),
            ("//nobs-t-x:nobs-t-not-a-secret@host/", None),
            (
                "http://nobs-t-x:nobs-t-not-a-secret@h:3000/path?q=a@b",
                None,
            ),
            ("http://host/x?mail=a@b", None),
            ("http://host/a@b", None),
            ("http://[::1]:8080/x", Some("8080")),
            ("host:/x", None),
            ("host:99999", None),
            ("http://host:8080/users/@me", None),
            ("http://host/x?t=10:30&mail=a@b", None),
            ("http://[::1]/a@b", None),
        ];
        for (given, port) in cases {
            assert_eq!(address_port(given).as_deref(), port, "{given}");
        }
    }

    #[test]
    fn lab_files_name_the_project_folder_only_for_a_project() {
        let dir = PathBuf::from("/lab");
        let file = dir.join("containerlab/lab.clab.yml");
        let of = |nodes: Option<Nodes>, topology: Option<PathBuf>| {
            LabFiles::of(&lab_start(nodes, topology)).map(|files| (files.topology, files.project))
        };

        assert_eq!(
            of(Some(Nodes::Project), Some(file.clone())),
            Some((file.clone(), Some(dir)))
        );
        assert_eq!(
            of(Some(Nodes::Topology), Some(file.clone())),
            Some((file.clone(), None))
        );
        assert_eq!(of(None, Some(file)), None);
        assert_eq!(of(Some(Nodes::Project), None), None);
    }

    #[test]
    fn lab_files_carry_the_lab_folder_and_the_one_source_of_the_start_or_its_open_error() {
        let topology = Some(PathBuf::from("/lab/containerlab/lab.clab.yml"));
        let held = environment_source();
        let with = |source: Option<Arc<dyn SourceOfTruth>>, source_error: Option<&str>| {
            LabFiles::of(&Start {
                source,
                source_error: source_error.map(str::to_string),
                ..lab_start(Some(Nodes::Topology), topology.clone())
            })
            .unwrap()
        };

        let files = with(Some(Arc::clone(&held)), None);
        assert_eq!(files.dir, PathBuf::from("/lab"));
        assert!(Arc::ptr_eq(files.source.as_ref().unwrap(), &held));
        assert_eq!(
            with(None, Some("refused")).source.err(),
            Some("refused".to_string())
        );
    }

    #[test]
    fn each_node_is_rendered_with_the_template_of_its_own_kind() {
        let dir = std::env::temp_dir().join(format!("nobs-poll-kinds-{}", std::process::id()));
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/project-two-node");
        fs::create_dir_all(dir.join("templates")).unwrap();
        fs::copy(
            fixture.join("templates/srl.j2"),
            dir.join("templates/srl.j2"),
        )
        .unwrap();
        let topology = dir.join("lab.clab.yml");
        let nodes = "name: nobs-t-kinds\ntopology:\n  nodes:\n    nobs-t-srl1:\n      kind: nokia_srlinux\n    nobs-t-srl2:\n      kind: ceos\n";
        fs::write(&topology, nodes).unwrap();
        let vars = fs::read_to_string(fixture.join("expected/lab_vars.yml")).unwrap();
        let source: Arc<dyn SourceOfTruth> = Arc::new(nobs_core::sot::Fixed::from_lab_vars(
            &nobs_core::lab_vars::read(&vars).unwrap(),
        ));
        let files = LabFiles {
            dir: dir.clone(),
            topology,
            project: None,
            source: Ok(source),
        };

        let Update::Intended(texts) = intended_texts(&files) else {
            panic!("not an intended update");
        };
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(texts.len(), 2);
        assert_eq!(texts[0].0, "nobs-t-srl1");
        assert!(texts[0].1.is_ok(), "{:?}", texts[0].1);
        assert_eq!(texts[1].0, "nobs-t-srl2");
        assert!(
            matches!(texts[1].1, Err(nobs_core::intended::Failure::NoTemplate(_))),
            "{:?}",
            texts[1].1
        );
        assert_eq!(texts[0].2, Some(device::Syntax::SrLinux));
        assert_eq!(texts[1].2, None);
    }

    #[test]
    fn the_poller_takes_the_shells_old_name_over_the_new_name_in_the_stacks_file() {
        let stack = stack("ws", &[("METRICS_URL", "http://127.0.0.1:19091")]);
        let shell =
            |name: &str| (name == "PROMETHEUS_URL").then(|| "http://127.0.0.1:19090".to_string());

        let urls = stack_urls(&stack, None, &shell);

        assert_eq!(urls.prometheus, "http://127.0.0.1:19090");
        assert!(urls.is_set(Service::Metrics));
    }
}
