use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use nobs_core::alertmanager::Alert;
use nobs_core::containerlab::sudo_refused_line;
use nobs_core::device::{error_line, Error as DeviceError, PASSWORD, USER};
use nobs_core::environment::{derived_environment, Allow, Backend};
use nobs_core::intended::Failure;
use nobs_core::lab::{services, Service};
use nobs_core::lab_vars;
use nobs_core::locate::{locate, Kind, Located, Nodes};
use nobs_core::loki::Line as LokiLine;
use nobs_core::names::Kind as NamesKind;
use nobs_core::prefect::FlowRun;
use nobs_core::project::Rendered;
use nobs_core::prometheus::Sample;
use nobs_core::sot::{Device, Fixed, Interface, Session, SourceOfTruth};
use nobs_core::status::{self, Urls};
use nobs_tui::actions::{Action, Ask, Row, ACTIONS};
use nobs_tui::book::NodeRow;
use nobs_tui::history::{Key, Series};
use nobs_tui::shell::{stacks, Health, Reach};
use nobs_tui::theme::{Depth, Role, Theme};
use nobs_tui::{
    data, draw, handle, measure, view, Command, End, Focus, Shell, SondaTarget, Stack, StackKind,
    Start, Tab, Update, Workbench,
};
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;

const CLOCK_SECONDS: u64 = 1_794_231_727;
const ENV_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/fixtures/env-one");
const ENV_ONE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tests/fixtures/env-one/lab_vars.yml"
);
const BOOK_LAB: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/fixtures/book-lab");
const LAB_DIR: &str = "/home/me/book-lab";
const PROJECT_LAB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tests/fixtures/project-two-node"
);
const LONG_LAB_DIR: &str = "/home/me/labs/network-observability/book-lab";
const ALREADY_EXIST: &str = "nobs: lab deploy: node containers already exist (clab-nobs-t-book-nobs-t-srl1, clab-nobs-t-book-nobs-t-srl2); run nobs lab destroy first";
const LONG_DIR: &str = "/Users/netpanda/projects/nobs/target/slice-21-workshops/workshops/packt";
const SIZES: [(u16, u16); 2] = [(60, 15), (100, 30)];
const ENVIRONMENT: [(&str, &str, u16, &str); 7] = [
    ("grafana", "running", 3000, "41 seconds ago"),
    ("prometheus", "running", 9090, "41 seconds ago"),
    ("loki", "running", 3001, "40 seconds ago"),
    ("alertmanager", "running", 9093, "40 seconds ago"),
    ("infrahub", "running", 8000, "38 seconds ago"),
    ("prefect", "running", 4200, "37 seconds ago"),
    ("sonda", "running", 8085, "36 seconds ago"),
];
const DEMO: [(&str, &str, u16, &str); 3] = [
    ("web", "exited", 0, "2 days ago"),
    ("db", "exited", 0, "2 days ago"),
    ("cache", "exited", 0, "2 days ago"),
];
const PACKT: [&str; 2] = ["grafana", "prometheus"];
const CH2: [&str; 1] = ["builder"];
const LOG_LINES: [&str; 4] = [
    r#"level=warn ts=13:41:58 msg="ingester not ready""#,
    r#"level=info ts=13:41:59 msg="ring state JOINING""#,
    r#"level=info ts=13:42:01 msg="ring state ACTIVE""#,
    r#"level=info ts=13:42:01 msg="Loki started""#,
];
const SCENARIOS: &str = r#"{"scenarios":[{"id":"a1b2c3d4e5","name":"cpu","state":"running","elapsed_secs":12,"degraded":false}]}"#;

fn stack(name: &str, env: &[(&str, &str)]) -> Stack {
    let path = PathBuf::from("/home/me/ws").join(name);
    let backend = match env.iter().any(|(key, _)| *key == "INFRAHUB_ADDRESS") {
        true => Backend::Infrahub {
            load_from: None,
            schema: None,
        },
        false => Backend::File {
            path: PathBuf::from("devices.yml"),
        },
    };
    Stack {
        name: name.to_string(),
        kind: StackKind::Environment,
        compose: path.join("docker-compose.yml"),
        path,
        project: Some(name.to_string()),
        env: env
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        shows_sonda: false,
        environment: Some(derived_environment(name, backend)),
        refused: None,
    }
}

fn ps(rows: &[(&str, &str, u16, &str)]) -> Vec<Service> {
    let text: Vec<String> = rows
        .iter()
        .map(|(name, state, port, age)| {
            format!(
                r#"{{"Service":"{name}","State":"{state}","Publishers":[{{"PublishedPort":{port}}}],"RunningFor":"{age}"}}"#
            )
        })
        .collect();
    services(&text.join("\n")).unwrap()
}

fn defined(names: &[&str]) -> Result<Vec<String>, String> {
    Ok(names.iter().map(|name| name.to_string()).collect())
}

fn listing(index: usize, rows: Vec<Service>) -> Update {
    let mut names: Vec<String> = rows.iter().map(|row| row.name.clone()).collect();
    names.sort();
    names.dedup();
    Update::Services(index, Ok(names), Ok(rows))
}

fn health() -> Vec<Health> {
    ENVIRONMENT
        .iter()
        .map(|(name, ..)| Health {
            service: name.to_string(),
            state: match *name {
                "loki" => "down",
                "infrahub" => "http 503",
                _ => "ok",
            }
            .to_string(),
        })
        .collect()
}

fn press(model: &mut Shell, code: KeyCode) {
    handle(model, KeyEvent::new(code, KeyModifiers::NONE));
}

fn sonda_only() -> Stack {
    let path = PathBuf::from("/home/me");
    Stack {
        name: "sonda only".to_string(),
        kind: StackKind::Sonda,
        compose: path.clone(),
        path,
        project: None,
        env: [(
            "SONDA_SERVER_URL".to_string(),
            "http://localhost:8080".to_string(),
        )]
        .into_iter()
        .collect(),
        shows_sonda: true,
        environment: None,
        refused: None,
    }
}

fn clock() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(CLOCK_SECONDS)
}

fn begin(lab: Option<Located>, stacks: Vec<Stack>, home: Workbench) -> Start {
    Start {
        nodes: lab.as_ref().and_then(Located::nodes),
        topology: lab.as_ref().map(Located::topology),
        backend: lab.as_ref().map(|lab| lab.environment().sot.backend),
        lab,
        stacks,
        sonda: SondaTarget {
            server: None,
            api_key: None,
        },
        home,
        chooser: true,
        source: None,
        source_error: None,
        source_service: None,
        urls: Urls::defaults(),
        program: PathBuf::from("nobs"),
        login: Arc::new(found),
    }
}

fn environment_start(lab: Option<Located>, stacks: Vec<Stack>) -> Start {
    let lab = lab.unwrap_or_else(|| Located {
        dir: stacks[0].path.clone(),
        kind: Kind::Environment(stacks[0].environment.clone().unwrap()),
    });
    Start {
        chooser: false,
        source: Some(Arc::new(lab_vars_source(Path::new(ENV_ONE)))),
        ..begin(Some(lab), stacks, Workbench::Devices)
    }
}

fn found(name: &str) -> Option<String> {
    match name {
        USER => Some("nobs-t-x".to_string()),
        PASSWORD => Some("nobs-t-not-a-secret".to_string()),
        _ => None,
    }
}

fn login_prompt(password: bool) -> Shell {
    let mut model = devices_model_finding(BOOK_LAB, "containerlab/lab_vars.yml", LAB_DIR, |_| None);
    press(&mut model, KeyCode::Char('g'));
    for typed in "nobs-t-x".chars() {
        press(&mut model, KeyCode::Char(typed));
    }
    if password {
        press(&mut model, KeyCode::Enter);
        for typed in "nobs-t-not-a-secret".chars() {
            press(&mut model, KeyCode::Char(typed));
        }
    }
    model
}

fn model(chooser: bool, logs_failed: bool) -> Shell {
    model_with(chooser, logs_failed, None, None)
}

fn model_with(
    chooser: bool,
    logs_failed: bool,
    source: Option<Arc<dyn SourceOfTruth>>,
    lab: Option<Located>,
) -> Shell {
    model_among(chooser, logs_failed, source, lab, None)
}

fn model_among(
    chooser: bool,
    logs_failed: bool,
    source: Option<Arc<dyn SourceOfTruth>>,
    lab: Option<Located>,
    refused: Option<Stack>,
) -> Shell {
    let start = Instant::now();
    let mut stacks = vec![
        stack(
            "autocon5",
            &[
                ("INFRAHUB_ADDRESS", "http://localhost:8000"),
                ("SONDA_SERVER_URL", "http://localhost:8085"),
            ],
        ),
        stack("packt", &[]),
        stack("demo", &[]),
    ];
    stacks.extend(refused);
    if chooser {
        stacks.push(sonda_only());
    }
    let begun = if chooser {
        begin(lab, stacks, Workbench::Services)
    } else {
        environment_start(lab, stacks)
    };
    let mut model = Shell::new(Start {
        source: source.or_else(|| begun.source.clone()),
        urls: Urls {
            set: vec![status::Service::Flows],
            ..Urls::defaults()
        },
        ..begun
    });
    if !chooser {
        press(&mut model, KeyCode::Char('2'));
    }
    model.tick(start, clock(), (80, 24));
    if logs_failed {
        model.apply(Update::Logs(
            0,
            "grafana".to_string(),
            Err("exit 1".to_string()),
        ));
        model.tick(start + Duration::from_secs(10), clock(), (80, 24));
    }
    model.apply(listing(0, ps(&ENVIRONMENT)));
    model.apply(Update::Health(0, health()));
    model.apply(Update::Services(1, defined(&PACKT), Ok(Vec::new())));
    model.apply(listing(2, ps(&DEMO)));
    model
}

fn labels(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

fn sample(pairs: &[(&str, &str)], value: f64) -> Sample {
    Sample {
        labels: labels(pairs),
        value,
    }
}

fn metrics() -> Vec<Sample> {
    let mut samples = Vec::new();
    let peers = [
        ("srl1", "10.1.2.2", 1.0),
        ("srl1", "10.1.7.2", 1.0),
        ("srl1", "10.1.99.2", 5.0),
        ("srl2", "10.1.2.1", 1.0),
        ("srl2", "10.1.7.1", 1.0),
        ("srl2", "10.1.11.1", 1.0),
    ];
    for (device, peer, value) in peers {
        samples.push(session_sample(device, peer, value));
    }
    for device in ["srl1", "srl2"] {
        for (name, oper) in [
            ("ethernet-1/1", 1.0),
            ("ethernet-1/10", 1.0),
            ("ethernet-1/11", 2.0),
        ] {
            samples.extend(interface_samples(device, name, oper));
        }
    }
    samples
}

fn session_sample(device: &str, peer: &str, value: f64) -> Sample {
    sample(
        &[
            ("__name__", "bgp_oper_state"),
            ("device", device),
            ("peer_address", peer),
            ("afi_safi_name", "ipv4-unicast"),
            ("name", "default"),
        ],
        value,
    )
}

fn interface_samples(device: &str, name: &str, oper: f64) -> [Sample; 2] {
    [
        ("interface_admin_state", 1.0),
        ("interface_oper_state", oper),
    ]
    .map(|(metric, value)| {
        sample(
            &[("__name__", metric), ("device", device), ("name", name)],
            value,
        )
    })
}

fn alert(state: &str, silenced: bool, peer: &str, starts_at: &str) -> Alert {
    Alert {
        labels: labels(&[
            ("alertname", "BgpSessionNotUp"),
            ("device", "srl1"),
            ("peer_address", peer),
            ("severity", "warning"),
        ]),
        state: state.to_string(),
        silenced,
        inhibited: false,
        starts_at: starts_at.to_string(),
        silenced_by: Vec::new(),
        annotations: BTreeMap::new(),
    }
}

fn alerts() -> Vec<Alert> {
    vec![
        alert("active", false, "10.1.99.2", "2026-11-09T13:41:46Z"),
        alert("suppressed", true, "10.1.2.2", "2026-11-09T13:40:35Z"),
    ]
}

fn nanoseconds(seconds_before_clock: u64, extra: i64) -> i64 {
    i64::try_from((CLOCK_SECONDS - seconds_before_clock) * 1_000_000_000).unwrap() + extra
}

fn loki_line(seconds_before_clock: u64, extra: i64, text: &str) -> LokiLine {
    LokiLine {
        nanoseconds: nanoseconds(seconds_before_clock, extra),
        text: text.to_string(),
    }
}

fn device_logs() -> Vec<LokiLine> {
    vec![
        loki_line(
            50,
            500_000_000,
            "chassis|1044|8|00012|Temperature sensor cpu: temperature is normal",
        ),
        loki_line(
            50,
            0,
            r#"{"message":"BGP neighbor 10.1.7.2: state changed to idle"}"#,
        ),
        loki_line(
            60,
            0,
            r#"{"message":"BGP neighbor 10.1.99.2: connection refused — retrying in 30 seconds","source":{"host":"srl1"}}"#,
        ),
        loki_line(
            70,
            0,
            r#"{"message":"BGP neighbor 10.1.7.2: state changed to active","source":{"host":"srl1"}}"#,
        ),
        loki_line(
            100,
            0,
            r#"{"message":"BGP neighbor 10.1.99.2: TCP session establishment failed","source":{"host":"srl1"}}"#,
        ),
    ]
}

fn rcas() -> Vec<LokiLine> {
    vec![loki_line(
        79,
        500_000_000,
        r#"{"timestamp":"2026-11-09T13:40:48.500Z","severity":"info","message":"AI RCA:\nAI RCA disabled (set ENABLE_AI_RCA=true to enable the analysis).","labels":{"ai_rca":"true","device":"srl1","peer_address":"10.1.99.2","source":"prefect"},"fields":{}}"#,
    )]
}

fn flow_runs() -> Vec<FlowRun> {
    [
        ("evidence", "2026-11-09T13:40:46Z"),
        ("policy", "2026-11-09T13:40:47Z"),
        ("action", "2026-11-09T13:40:48Z"),
    ]
    .into_iter()
    .map(|(name, start_time)| FlowRun {
        id: format!("id-{name}"),
        name: format!("{name} | srl1:10.1.99.2"),
        device: Some("srl1".to_string()),
        peer: Some("10.1.99.2".to_string()),
        start_time: start_time.to_string(),
        state: "COMPLETED".to_string(),
        parent_task_run_id: None,
    })
    .collect()
}

fn devices_model() -> Shell {
    let source =
        Fixed::from_lab_vars(&lab_vars::read(&fs::read_to_string(ENV_ONE).unwrap()).unwrap());
    source.set_maintenance("srl2", true).unwrap();
    let devices = source.devices().unwrap();
    let mut model = model_with(false, false, Some(Arc::new(source)), None);
    press(&mut model, KeyCode::Char('1'));
    model.apply(Update::Devices(Ok(devices)));
    model.apply(Update::Metrics(Ok(metrics())));
    model.apply(Update::Alerts(Ok(alerts())));
    model.apply(Update::DeviceLogs("srl1".to_string(), Ok(device_logs())));
    model.apply(Update::Rcas("srl1".to_string(), Ok(rcas())));
    model.apply(Update::FlowRuns(Ok(flow_runs())));
    model
}

fn on_tab(presses: usize) -> Shell {
    let mut model = devices_model();
    press(&mut model, KeyCode::Enter);
    for _ in 0..presses {
        press(&mut model, KeyCode::Char(']'));
    }
    model
}

fn autocon5() -> Located {
    let dir = PathBuf::from(ENV_DIR);
    let mut lab = locate(&dir, Some(&dir)).unwrap();
    lab.dir = PathBuf::from("/home/me/ws/autocon5");
    if let Kind::Environment(environment) = &mut lab.kind {
        environment.name = "autocon5".to_string();
    }
    lab
}

fn without_a_device() -> Shell {
    let mut lab = autocon5();
    if let Kind::Environment(environment) = &mut lab.kind {
        environment.sot.backend = Backend::File {
            path: PathBuf::from("lab_vars.yml"),
        };
    }
    let empty = Fixed::from_lab_vars(&lab_vars::LabVars {
        devices: Vec::new(),
    });
    let mut model = model_with(false, false, Some(Arc::new(empty)), Some(lab));
    press(&mut model, KeyCode::Char('1'));
    model.apply(Update::Alerts(Ok(alerts())));
    model.apply(Update::Devices(Ok(Vec::new())));
    model
}

fn logs_model(paused: bool) -> Shell {
    let mut model = model(false, false);
    press(&mut model, KeyCode::Enter);
    press(&mut model, KeyCode::Char('j'));
    press(&mut model, KeyCode::Char('j'));
    press(&mut model, KeyCode::Enter);
    let lines = LOG_LINES.iter().map(|line| format!("13:42:02 {line}"));
    model.apply(Update::Logs(0, "loki".to_string(), Ok(lines.collect())));
    if paused {
        press(&mut model, KeyCode::Char('f'));
    }
    model
}

fn simulator_model() -> Shell {
    let mut model = model(false, false);
    let mut rows = ps(&ENVIRONMENT);
    rows[6].name = "sonda-server".to_string();
    model.apply(listing(0, rows));
    for _ in 0..6 {
        press(&mut model, KeyCode::Char('j'));
    }
    press(&mut model, KeyCode::Enter);
    model
}

fn sonda_model() -> Shell {
    let mut model = simulator_model();
    press(&mut model, KeyCode::Char('['));
    let at = model.now();
    model.apply(Update::Sonda(data::Update {
        at,
        list: Ok(SCENARIOS.to_string()),
        selected: Some((
            "a1b2c3d4e5".to_string(),
            Ok(r#"{"name":"cpu"}"#.to_string()),
            Ok(r#"{"state":"running"}"#.to_string()),
        )),
    }));
    model
}

fn pressed(key: char) -> Shell {
    let mut model = model(false, false);
    press(&mut model, KeyCode::Char(key));
    model
}

fn node(name: &str, state: Option<&str>) -> NodeRow {
    NodeRow {
        name: name.to_string(),
        kind: "nokia_srlinux".to_string(),
        state: state.map(str::to_string),
    }
}

fn lab_model() -> Shell {
    lab_model_in(LAB_DIR)
}

fn lab_model_in(dir: &str) -> Shell {
    let mut model = unpolled_lab_model(dir);
    model.apply(Update::Nodes(Ok(vec![
        node("nobs-t-srl2", None),
        node("nobs-t-srl1", Some("running")),
    ])));
    model
}

fn unpolled_lab_model(lab_dir: &str) -> Shell {
    let dir = PathBuf::from(BOOK_LAB);
    let mut lab = locate(&dir, Some(&dir)).unwrap();
    let mut chapters = stacks(Some(&lab), Vec::new()).unwrap();
    for chapter in &mut chapters {
        chapter.path = PathBuf::from(lab_dir);
    }
    let backend = Some(lab.environment().sot.backend);
    lab.dir = PathBuf::from(lab_dir);
    let mut model = Shell::new(Start {
        chooser: false,
        source: Some(Arc::new(lab_vars_source(
            &dir.join("containerlab/lab_vars.yml"),
        ))),
        backend,
        ..begin(Some(lab), chapters, Workbench::Lab)
    });
    model.tick(Instant::now(), clock(), (80, 24));
    model.apply(listing(
        0,
        ps(&[("grafana", "running", 3000, "41 seconds ago")]),
    ));
    model.apply(Update::Services(1, defined(&CH2), Ok(Vec::new())));
    model
}

fn lab_vars_source(path: &Path) -> Fixed {
    let text = fs::read_to_string(path).unwrap();
    Fixed::from_lab_vars(&lab_vars::read(&text).unwrap())
}

fn lab_devices_model() -> Shell {
    devices_model_in(BOOK_LAB, "containerlab/lab_vars.yml", LAB_DIR)
}

fn devices_model_in(fixture: &str, lab_vars: &str, lab_dir: &str) -> Shell {
    devices_model_finding(fixture, lab_vars, lab_dir, found)
}

fn devices_model_finding(
    fixture: &str,
    lab_vars: &str,
    lab_dir: &str,
    login: fn(&str) -> Option<String>,
) -> Shell {
    let dir = PathBuf::from(fixture);
    let mut lab = locate(&dir, Some(&dir)).unwrap();
    let mut chapters = stacks(Some(&lab), Vec::new()).unwrap();
    for chapter in &mut chapters {
        chapter.path = PathBuf::from(lab_dir);
    }
    let backend = Some(lab.environment().sot.backend);
    lab.dir = PathBuf::from(lab_dir);
    let source = lab_vars_source(&dir.join(lab_vars));
    let devices = source.devices().unwrap();
    let mut model = Shell::new(Start {
        chooser: false,
        source: Some(Arc::new(source)),
        backend,
        login: Arc::new(login),
        ..begin(Some(lab), chapters, Workbench::Devices)
    });
    model.tick(Instant::now(), clock(), (80, 24));
    for index in 0..model.stacks().len() {
        model.apply(Update::Services(index, defined(&[]), Ok(Vec::new())));
    }
    model.apply(Update::Devices(Ok(devices)));
    model
}

fn on_lab_tab(presses: usize) -> Shell {
    let mut model = lab_devices_model();
    press(&mut model, KeyCode::Enter);
    for _ in 0..presses {
        press(&mut model, KeyCode::Char(']'));
    }
    model
}

fn config_shown() -> Shell {
    let mut model = on_lab_tab(0);
    press(&mut model, KeyCode::Char('g'));
    let first = "set / acl acl-filter cpm type ipv4 statistics-per-entry true".to_string();
    let entries = (1..=40).map(|entry| {
        format!(
            "set / acl acl-filter cpm type ipv4 entry {} match ipv4 protocol icmp",
            entry * 10
        )
    });
    for line in [first].into_iter().chain(entries) {
        model.apply(Update::ActionLine(line));
    }
    model.apply(Update::ActionEnded(End::Exited(0)));
    press(&mut model, KeyCode::Esc);
    model
}

fn long_question() -> Shell {
    let packt = Stack {
        path: PathBuf::from(LONG_DIR),
        ..stack("nobs-t-packt", &[])
    };
    let mut model = Shell::new(environment_start(None, vec![packt]));
    press(&mut model, KeyCode::Char('2'));
    model.tick(Instant::now(), clock(), (80, 24));
    press(&mut model, KeyCode::Char('X'));
    model
}

fn refused() -> Shell {
    refused_in(LAB_DIR)
}

fn refused_in(dir: &str) -> Shell {
    let mut model = lab_model_in(dir);
    press(&mut model, KeyCode::Char('D'));
    press(&mut model, KeyCode::Char('y'));
    model.apply(Update::ActionLine(ALREADY_EXIST.to_string()));
    later(&mut model, 2);
    model.apply(Update::ActionEnded(End::Exited(1)));
    model
}

fn later(model: &mut Shell, seconds: u64) {
    let now = model.now() + Duration::from_secs(seconds);
    model.tick(now, clock(), (80, 24));
}

fn deployed(end: End) -> Shell {
    deployed_after(41, end)
}

fn deployed_after(seconds: u64, end: End) -> Shell {
    let mut model = lab_model();
    press(&mut model, KeyCode::Char('D'));
    press(&mut model, KeyCode::Char('y'));
    later(&mut model, seconds);
    model.apply(Update::ActionEnded(end));
    model
}

fn ran(end: Option<End>, folded: bool) -> Shell {
    let mut model = model(false, false);
    press(&mut model, KeyCode::Char('u'));
    for line in [
        " Container autocon5-grafana-1  Starting",
        " Container autocon5-grafana-1  Started",
    ] {
        model.apply(Update::ActionLine(line.to_string()));
    }
    if let Some(end) = end {
        if end != End::Exited(0) {
            model.apply(Update::ActionLine(
                "nobs: up: compose up failed".to_string(),
            ));
        }
        later(&mut model, 41);
        model.apply(Update::ActionEnded(end));
    }
    if folded {
        press(&mut model, KeyCode::Esc);
    }
    model
}

fn answered(mut model: Shell, count: usize) -> Shell {
    for index in 1..=count {
        model.apply(Update::ActionLine(format!(" Step {index:02}  done")));
    }
    later(&mut model, 41);
    model.apply(Update::ActionEnded(End::Exited(0)));
    model
}

fn settled(model: &mut Shell, width: u16, height: u16) {
    model.tick(model.now(), clock(), (width, height));
    measure(model, Rect::new(0, 0, width, height));
}

fn focused(mut model: Shell, width: u16, height: u16) -> Shell {
    settled(&mut model, width, height);
    if model.run_pane() && model.focus() != Focus::Run {
        press(&mut model, KeyCode::Char('o'));
        settled(&mut model, width, height);
    }
    model
}

fn scrolled(mut model: Shell, presses: usize, width: u16, height: u16) -> Shell {
    for _ in 0..presses {
        press(&mut model, KeyCode::Char('k'));
        settled(&mut model, width, height);
    }
    model
}

fn not_stopped() -> Shell {
    let mut model = ran(None, false);
    handle(
        &mut model,
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
    );
    later(&mut model, 7);
    model.apply(Update::ActionEnded(End::NotStopped { group: 4242 }));
    model
}

fn pinned(model: Shell, name: &str, width: u16, height: u16) {
    let actual = lines(&render(model, width, height));

    let failure = mismatch(name, width, height, &actual);

    assert!(failure.is_none(), "{}", failure.unwrap_or_default());
}

fn theme() -> Theme {
    Theme::new(Depth::Ansi16)
}

fn good() -> Color {
    theme().good().fg.unwrap()
}

fn warning() -> Color {
    theme().warning().fg.unwrap()
}

fn bad() -> Color {
    theme().bad().fg.unwrap()
}

fn dim() -> Modifier {
    theme().dim().add_modifier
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

fn row_has_no_green(buffer: &Buffer, y: u16) -> bool {
    (0..buffer.area.width).all(|x| buffer[(x, y)].fg != good())
}

fn render(mut model: Shell, width: u16, height: u16) -> Buffer {
    let now = model.now() + Duration::from_secs(2);
    model.tick(now, clock(), (width, height));
    measure(&mut model, Rect::new(0, 0, width, height));
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| draw(frame, &model))
        .unwrap()
        .buffer
        .clone()
}

fn lines(buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    (0..area.height)
        .map(|y| {
            let row: String = (0..area.width).map(|x| buffer[(x, y)].symbol()).collect();
            row.trim_end().to_string()
        })
        .collect()
}

fn question_rows(screen: &[String]) -> Vec<String> {
    let title = "╭ question ";
    let top = screen
        .iter()
        .position(|line| line.contains(title))
        .unwrap_or_else(|| panic!("no question in\n{}", screen.join("\n")));
    let left = screen[top].split(title).next().unwrap().chars().count();
    let right = |line: &str, edge| line.chars().skip(left).position(|letter| letter == edge);
    let width = right(&screen[top], '╮').unwrap();
    screen[top + 1..]
        .iter()
        .take_while(|line| right(line, '╰') != Some(0))
        .map(|line| {
            let inside: String = line.chars().skip(left + 1).take(width - 1).collect();
            inside.trim().to_string()
        })
        .collect()
}

fn mismatch(name: &str, width: u16, height: u16, actual: &[String]) -> Option<String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/golden/{name}-{width}x{height}.txt"));
    let expected = fs::read_to_string(&path);
    let same = expected
        .as_ref()
        .is_ok_and(|text| text.lines().eq(actual.iter().map(String::as_str)));
    (!same).then(|| {
        format!(
            "{name} {width}x{height}\n--- expected ({})\n{}\n--- actual\n{}",
            path.display(),
            expected.unwrap_or_else(|error| format!("cannot read the file: {error}")),
            actual.join("\n")
        )
    })
}

fn golden(name: &str, build: impl Fn() -> Shell) {
    golden_at(name, |_, _| build());
}

fn golden_at(name: &str, build: impl Fn(u16, u16) -> Shell) {
    let failures: Vec<String> = SIZES
        .into_iter()
        .filter_map(|(width, height)| {
            let actual = lines(&render(build(width, height), width, height));
            mismatch(name, width, height, &actual)
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

fn position(buffer: &Buffer, anchor: &str, needle: &str) -> (u16, u16) {
    for y in 2..buffer.area.height {
        let row: String = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        let found = row
            .find(anchor)
            .and_then(|at| row[at..].find(needle).map(|offset| at + offset));
        if let Some(offset) = found {
            return (u16::try_from(row[..offset].chars().count()).unwrap(), y);
        }
    }
    panic!(
        "{needle} after {anchor} not in\n{}",
        lines(buffer).join("\n")
    );
}

#[test]
fn the_chooser_frame_is_pinned() {
    golden("chooser", || model(true, false));
}

#[test]
fn the_chooser_frame_with_a_refused_environment_is_pinned() {
    let build = || {
        let refused = Stack {
            environment: None,
            refused: Some(
                "kind: no longer used; nobs.toml now describes an environment".to_string(),
            ),
            ..stack("old-lab", &[])
        };
        model_among(true, false, None, None, Some(refused))
    };
    golden("chooser-refused", build);
    let buffer = render(build(), 60, 15);
    assert_eq!(buffer_cell(&buffer, "old-lab", "● refused").fg, bad());
}

#[test]
fn the_reopened_chooser_frame_is_pinned() {
    golden("chooser-reopened", || {
        let mut model = model_with(false, false, None, Some(autocon5()));
        press(&mut model, KeyCode::Char('e'));
        model
    });
}

#[test]
fn the_question_before_another_environment_opens_is_pinned() {
    golden("chooser-open-question", || {
        let mut model = model_with(false, false, None, Some(autocon5()));
        press(&mut model, KeyCode::Char('u'));
        later(&mut model, 10);
        let mut model = after(
            model,
            &[KeyCode::Char('e'), KeyCode::Char('j'), KeyCode::Enter],
        );
        assert_eq!(model.take_pick(), Some(1));
        assert!(model.ask_to_open(1));
        model
    });
}

#[test]
fn the_chooser_is_a_centered_box_with_bold_names_dim_kinds_marked_states_and_dim_keys() {
    let buffer = render(model(true, false), 100, 30);

    let name = position(&buffer, "│  ", "packt");
    assert!(buffer[name].modifier.contains(Modifier::BOLD));
    let kind = position(&buffer, "packt", "environment");
    assert!(buffer[kind].modifier.contains(dim()));
    assert!(!buffer[kind].modifier.contains(Modifier::BOLD));
    let up = position(&buffer, "autocon5", "●");
    assert_eq!(buffer[up].fg, good());
    let left = position(&buffer, "", "╭ environments found");
    let right = position(&buffer, "environments found", "╮");
    assert_eq!(left.0, 99 - right.0);
    assert!(left.0 > 0);
    let header = position(&buffer, "│  ", "NAME");
    assert!(buffer[header].modifier.contains(dim()));
    assert!(buffer[header].modifier.contains(Modifier::BOLD));
    let screen = lines(&buffer);
    assert!(screen[29].contains("Enter open"), "{}", screen[29]);
    assert!(
        !screen[..29].iter().any(|row| row.contains("Enter open")),
        "{}",
        screen.join("\n")
    );
}

#[test]
fn the_lab_overview_labels_are_dim_and_their_values_are_not() {
    let mut model = deployed(End::Exited(0));
    press(&mut model, KeyCode::Esc);
    let buffer = render(model, 100, 30);

    for (label, value) in [("topology", "containerlab"), ("project", "netobs")] {
        let at = position(&buffer, &format!("││ {label} "), label);
        assert!(buffer[at].modifier.contains(dim()), "{label}");
        let at = position(&buffer, &format!("││ {label} "), value);
        assert!(!buffer[at].modifier.contains(dim()), "{value}");
    }
    for (anchor, value) in [("││ Nodes", "1 of 2"), ("││ ", "lab deploy")] {
        let at = position(&buffer, anchor, value);
        assert!(!buffer[at].modifier.contains(dim()), "{value}");
    }
}

#[test]
fn the_services_frame_is_pinned() {
    golden("services", || model(false, false));
}

const COMPOSE_PS: [&str; 8] = [
    r#"{"Service":"grafana","State":"running","Health":"","Publishers":[{"PublishedPort":3000}],"RunningFor":"41 seconds ago"}"#,
    r#"{"Service":"prometheus","State":"running","Health":"","Publishers":[{"PublishedPort":9090}],"RunningFor":"41 seconds ago"}"#,
    r#"{"Service":"loki","State":"running","Health":"","Publishers":[{"PublishedPort":3100}],"RunningFor":"40 seconds ago"}"#,
    r#"{"Service":"alertmanager","State":"running","Health":"","Publishers":[{"PublishedPort":9093}],"RunningFor":"40 seconds ago"}"#,
    r#"{"Service":"infrahub-server","State":"running","Health":"unhealthy","Publishers":[{"PublishedPort":8000}],"RunningFor":"About a minute ago"}"#,
    r#"{"Service":"prefect-server","State":"running","Health":"healthy","Publishers":[{"PublishedPort":4200}],"RunningFor":"2 minutes ago"}"#,
    r#"{"Service":"sonda-server","State":"running","Health":"","Publishers":[{"PublishedPort":8085}],"RunningFor":"2 hours ago"}"#,
    r#"{"Service":"telegraf","State":"exited","Health":"","ExitCode":1,"Publishers":[],"RunningFor":"3 days ago"}"#,
];

fn services_list() -> Shell {
    let mut model = model(false, false);
    model.apply(listing(0, services(&COMPOSE_PS.join("\n")).unwrap()));
    let probes = [
        "grafana",
        "prometheus",
        "loki",
        "alertmanager",
        "infrahub-server",
        "prefect-server",
        "sonda-server",
    ]
    .map(|name| Health {
        service: name.to_string(),
        state: if name == "loki" { "down" } else { "ok" }.to_string(),
    });
    model.apply(Update::Health(0, probes.to_vec()));
    model
}

#[test]
fn the_services_list_frame_is_pinned() {
    pinned(services_list(), "services-list", 120, 30);
    pinned(services_list(), "services-list", 80, 24);
}

#[test]
fn a_container_health_reads_the_device_words_in_their_roles() {
    let buffer = render(services_list(), 120, 30);

    for (service, word) in [("infrahub-server", "degraded"), ("prefect-server", "ok")] {
        let at = position(&buffer, service, &format!("● {word} "));
        let row = &lines(&buffer)[usize::from(at.1)];
        assert!(!row.contains("healthy"), "{row}");
    }
}

const PROMETHEUS_PS: &str = r#"{"Service":"prometheus","State":"running","Health":"","Image":"prom/prometheus:v2.52.0","Publishers":[{"URL":"0.0.0.0","TargetPort":9090,"PublishedPort":9090,"Protocol":"tcp"},{"URL":"::","TargetPort":9090,"PublishedPort":9090,"Protocol":"tcp"}],"RunningFor":"41 seconds ago"}"#;

const PROMETHEUS_LOG_LINES: [&str; 3] = [
    r#"level=info ts=13:41:57 msg="Starting Prometheus Server""#,
    r#"level=info ts=13:41:59 msg="TSDB started""#,
    r#"level=info ts=13:42:00 msg="Server is ready to receive web requests.""#,
];

const CONFIG_JSON: &str = r#"{"name":"autocon5","services":{"prometheus":{"image":"prom/prometheus:v2.52.0","depends_on":{"loki":{"condition":"service_started"},"alertmanager":{"condition":"service_started"}}}}}"#;

fn services_overview() -> Shell {
    let mut rows = COMPOSE_PS;
    rows[1] = PROMETHEUS_PS;
    let mut model = services_list();
    model.apply(listing(0, services(&rows.join("\n")).unwrap()));
    press(&mut model, KeyCode::Char('j'));
    model.apply(Update::Depends(0, nobs_core::lab::depends_on(CONFIG_JSON)));
    model.apply(Update::Version(
        status::Service::Metrics,
        "2.52.0".to_string(),
    ));
    let lines = PROMETHEUS_LOG_LINES
        .iter()
        .map(|line| format!("13:42:02 {line}"));
    model.apply(Update::Logs(
        0,
        "prometheus".to_string(),
        Ok(lines.collect()),
    ));
    model
}

#[test]
fn the_services_overview_frame_is_pinned() {
    pinned(services_overview(), "services-overview", 120, 30);
    pinned(services_overview(), "services-overview", 80, 24);
    pinned(services_overview(), "services-overview", 150, 40);
}

#[test]
fn the_services_logs_frame_is_pinned() {
    let mut model = services_overview();
    press(&mut model, KeyCode::Tab);
    pinned(model, "services-logs", 120, 30);
}

#[test]
fn the_service_overview_has_bold_headings_dim_labels_and_the_state_as_a_chip() {
    let buffer = render(services_overview(), 120, 30);

    for heading in ["Ports", "Depends on", "Last lines"] {
        let at = position(&buffer, &format!("││ {heading}"), heading);
        assert!(buffer[at].modifier.contains(Modifier::BOLD), "{heading}");
    }
    for label in ["image", "role", "state", "version", "health"] {
        let at = position(&buffer, &format!("││ {label} "), label);
        assert!(buffer[at].modifier.contains(dim()), "{label}");
    }
    let chip = theme().chip(Role::Good);
    let state = position(&buffer, "││ state", "running");
    assert_eq!(Some(buffer[state].bg), chip.bg);
    assert_eq!(Some(buffer[(state.0 - 1, state.1)].bg), chip.bg);
    let image = position(&buffer, "││ image", "prom");
    assert_eq!(state.0, image.0);
}

#[test]
fn a_wide_service_overview_shows_the_last_lines_right_of_the_facts() {
    let buffer = render(services_overview(), 230, 40);
    let screen = lines(&buffer).join("\n");
    let find = |needle: &str| {
        (0..buffer.area.height)
            .find_map(|y| cell_x(&buffer, y, needle).map(|x| (x, y)))
            .unwrap_or_else(|| panic!("{needle} not in\n{screen}"))
    };

    let (image_x, image_y) = find("image ");
    let (last_x, last_y) = find("Last lines");
    let (ports_x, ports_y) = find("Ports");

    assert!(last_x > image_x + 40, "{screen}");
    assert!(last_y <= image_y, "{screen}");
    assert_eq!(ports_x, image_x, "{screen}");
    assert!(ports_y > last_y, "{screen}");
}

#[test]
fn a_service_log_line_has_a_dim_time_and_its_level_word_in_its_role() {
    let buffer = render(logs_model(false), 120, 30);

    let time = position(&buffer, "││", "13:42:02");
    assert!(buffer[time].modifier.contains(dim()));
    let warn = position(&buffer, "13:42:02  level=", "warn");
    assert_eq!(buffer[warn].fg, warning());
    let info = position(&buffer, "msg=\"Loki started", "Loki");
    assert_eq!(buffer[info].fg, Color::Reset);
}

#[test]
fn the_scenario_details_show_plays_as_a_dim_label() {
    let buffer = render(sonda_model(), 120, 30);

    let label = position(&buffer, "plays a", "plays");
    assert!(buffer[label].modifier.contains(dim()));
    let value = position(&buffer, "plays a", "a scenario");
    assert!(!buffer[value].modifier.contains(dim()));
}

#[test]
fn the_services_shell_frame_is_pinned() {
    let mut model = services_overview();
    let id = opened(&mut model);
    shell_output(&mut model, id, "/ # ls\r\nbin  etc  usr\r\n/ # ");
    pinned(model, "services-shell", 120, 30);
}

#[test]
fn the_services_scenarios_frame_is_pinned() {
    pinned(sonda_model(), "services-scenarios", 120, 30);
}

#[test]
fn the_address_of_a_port_is_accent_and_underlined_when_links_are_off() {
    let model = services_overview();
    let accent = model.theme().accent();
    let buffer = render(model, 120, 30);
    let (x, y) = position(&buffer, "9090 → 9090/tcp", "http://localhost:9090");

    let cell = &buffer[(x, y)];
    assert_eq!(cell.symbol(), "h");
    assert_eq!(Some(cell.fg), accent.fg);
    assert!(cell.modifier.contains(Modifier::UNDERLINED));
    assert!(lines(&buffer).iter().all(|row| !row.contains('\x1b')));
}

#[test]
fn the_address_of_a_port_is_one_link_cell_when_links_are_on() {
    let url = "http://localhost:9090";
    let (x, y) = position(
        &render(services_overview(), 120, 30),
        "9090 → 9090/tcp",
        url,
    );
    let mut model = services_overview();
    model.set_links(true);

    let buffer = render(model, 120, 30);

    let width = u16::try_from(url.len()).unwrap();
    assert_eq!(
        buffer[(x, y)].symbol(),
        format!("\x1b]8;;{url}\x1b\\{url}\x1b]8;;\x1b\\")
    );
    assert_eq!(
        buffer[(x, y)].diff_option,
        CellDiffOption::ForcedWidth(NonZeroU16::new(width).unwrap())
    );
    for covered in x + 1..x + width {
        assert_eq!(buffer[(covered, y)].diff_option, CellDiffOption::Skip);
    }
}

fn link_cells(buffer: &Buffer) -> Vec<&str> {
    buffer
        .content
        .iter()
        .map(|cell| cell.symbol())
        .filter(|symbol| symbol.contains('\x1b'))
        .collect()
}

fn linked(url: &str, text: &str) -> String {
    format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
}

fn sonda_at(address: &str) -> Stack {
    let mut sonda = sonda_only();
    sonda.env = [("SONDA_SERVER_URL".to_string(), address.to_string())]
        .into_iter()
        .collect();
    sonda
}

fn chooser_with_sonda_at(address: &str) -> Shell {
    let stacks = vec![stack("packt", &[]), sonda_at(address)];
    Shell::new(begin(None, stacks, Workbench::Services))
}

#[test]
fn the_sonda_address_of_the_chooser_is_one_link_cell_with_links_on_and_plain_text_with_links_off() {
    let url = "http://localhost:8080";
    let off = render(chooser_with_sonda_at(url), 100, 30);
    let at = position(&off, "sonda only", url);
    let mut model = chooser_with_sonda_at(url);
    model.set_links(true);

    let on = render(model, 100, 30);

    assert_eq!(off[at].symbol(), "h");
    assert!(off[at].modifier.contains(Modifier::UNDERLINED));
    assert_eq!(link_cells(&off), [""; 0]);
    assert_eq!(on[at].symbol(), linked(url, url));
    assert_eq!(link_cells(&on).len(), 1);
}

#[test]
fn a_sonda_address_that_is_cut_or_under_a_box_is_no_link() {
    let mut cut = chooser_with_sonda_at(&format!("http://{}:8080", "h".repeat(60)));
    cut.set_links(true);
    let mut covered = chooser_with_sonda_at("http://localhost:8080");
    covered.set_links(true);
    press(&mut covered, KeyCode::Char('?'));

    for model in [cut, covered] {
        let buffer = render(model, 60, 15);

        assert_eq!(link_cells(&buffer), [""; 0]);
        assert!(!buffer
            .content
            .iter()
            .any(|cell| cell.modifier.contains(Modifier::UNDERLINED)));
    }
}

fn urls_at(login: &str) -> Urls {
    Urls {
        prometheus: format!("http://{login}prometheus.test:9090"),
        loki: format!("http://{login}loki.test:3100"),
        alertmanager: format!("http://{login}alertmanager.test:9093"),
        infrahub: format!("http://{login}infrahub.test:8000"),
        set: vec![
            status::Service::Metrics,
            status::Service::Logs,
            status::Service::Alerts,
            status::Service::Sot,
        ],
        ..Urls::defaults()
    }
}

fn systems_model(env: &[(&str, &str)], urls: Urls, workbench: char) -> Shell {
    let mut model = Shell::new(Start {
        urls,
        ..environment_start(None, vec![stack("日本日本", env)])
    });
    model.apply(listing(0, Vec::new()));
    press(&mut model, KeyCode::Char(workbench));
    model
}

const WITH_INFRAHUB: [(&str, &str); 1] = [("INFRAHUB_ADDRESS", "http://infrahub.test:8000")];
const SYSTEMS: [(char, &str, &str); 4] = [
    ('1', "Infrahub", "http://infrahub.test:8000"),
    ('3', "Prometheus", "http://prometheus.test:9090"),
    ('3', "Loki", "http://loki.test:3100"),
    ('3', "Alertmanager", "http://alertmanager.test:9093"),
];

#[test]
fn each_system_name_of_the_dim_line_is_one_link_cell_with_links_on_and_plain_text_with_links_off() {
    for (workbench, name, url) in SYSTEMS {
        let off = render(
            systems_model(&WITH_INFRAHUB, urls_at(""), workbench),
            100,
            30,
        );
        let x = cell_x(&off, 1, name).unwrap();
        let mut model = systems_model(&WITH_INFRAHUB, urls_at(""), workbench);
        model.set_links(true);

        let on = render(model, 100, 30);

        let width = u16::try_from(name.len()).unwrap();
        for at in x..x + width {
            assert!(off[(at, 1)].modifier.contains(Modifier::UNDERLINED));
        }
        assert!(!off[(x + width, 1)].modifier.contains(Modifier::UNDERLINED));
        assert_eq!(link_cells(&off), [""; 0], "{name}");
        assert_eq!(on[(x, 1)].symbol(), linked(url, name));
        let beside = SYSTEMS.iter().filter(|(key, ..)| *key == workbench);
        assert_eq!(link_cells(&on).len(), beside.count(), "{name}");
    }
}

#[test]
fn a_system_name_that_left_the_dim_line_or_has_no_address_is_no_link() {
    let only = |service| Urls {
        set: vec![service],
        ..urls_at("")
    };
    let only_metrics = || only(status::Service::Metrics);
    let only_logs = only(status::Service::Logs);
    let prometheus = linked(SYSTEMS[1].2, SYSTEMS[1].1);
    let loki = linked(SYSTEMS[2].2, SYSTEMS[2].1);
    for (env, urls, workbench, width, expected) in [
        (&WITH_INFRAHUB[..], urls_at(""), '3', 60, vec![]),
        (
            &WITH_INFRAHUB,
            urls_at(""),
            '3',
            75,
            vec![prometheus.clone(), loki.clone()],
        ),
        (&WITH_INFRAHUB, only_metrics(), '3', 100, vec![prometheus]),
        (&WITH_INFRAHUB, only_logs, '3', 100, vec![loki]),
        (&WITH_INFRAHUB, only_metrics(), '1', 100, vec![]),
        (&[], urls_at(""), '1', 100, vec![]),
    ] {
        let mut model = systems_model(env, urls, workbench);
        model.set_links(true);

        let buffer = render(model, width, 30);

        let underlined = buffer.content[usize::from(width)..usize::from(width) * 2]
            .iter()
            .any(|cell| cell.modifier.contains(Modifier::UNDERLINED));
        assert_eq!(link_cells(&buffer), expected, "{workbench} {width}");
        assert_eq!(underlined, !expected.is_empty(), "{workbench} {width}");
    }
}

#[test]
fn a_login_inside_an_address_never_shows_in_a_link_of_the_chooser_or_of_the_dim_line() {
    for (model, count) in [
        (
            chooser_with_sonda_at(&format!("http://{LOGIN}sonda.test:8080")),
            1,
        ),
        (systems_model(&WITH_INFRAHUB, urls_at(LOGIN), '1'), 1),
        (systems_model(&WITH_INFRAHUB, urls_at(LOGIN), '3'), 3),
    ] {
        let mut model = model;
        model.set_links(true);

        let buffer = render(model, 100, 30);

        let links = link_cells(&buffer);
        assert_eq!(links.len(), count, "{links:?}");
        assert!(links.iter().all(|link| link.contains(".test:")));
        assert_no_login(&lines(&buffer));
    }
}

const LOGIN: &str = "nobs-t-x:nobs-t-not-a-secret@";

fn assert_no_login(rows: &[String]) {
    let screen = rows.join("\n");
    assert!(!screen.contains("nobs-t-x"), "{screen}");
    assert!(!screen.contains("nobs-t-not-a-secret"), "{screen}");
}

fn sonda_only_opened_with_a_login() -> Vec<String> {
    let address = format!("http://{LOGIN}sonda.test:8080");
    let model = sonda_opened_among(vec![stack("packt", &[]), sonda_at(&address)]);
    assert_eq!(model.sonda_address(1), address);
    lines(&render(model, 150, 40))
}

#[test]
fn the_header_shows_the_sonda_address_without_its_login() {
    let rows = sonda_only_opened_with_a_login();

    assert!(
        rows[0].contains(" sonda only http://sonda.test:8080 "),
        "{}",
        rows[0]
    );
    assert_no_login(&rows);
}

#[test]
fn the_dim_line_shows_the_sonda_address_without_its_login() {
    let rows = sonda_only_opened_with_a_login();

    assert!(
        rows[1].starts_with(" http://sonda.test:8080 › services"),
        "{}",
        rows[1]
    );
    assert_no_login(&rows);
}

#[test]
fn the_top_line_of_the_sonda_tab_shows_the_address_without_its_login() {
    let rows = sonda_only_opened_with_a_login();

    assert!(
        rows.iter()
            .any(|row| row.contains("││ http://sonda.test:8080  no answer yet")),
        "{}",
        rows.join("\n")
    );
    assert_no_login(&rows);
}

#[test]
fn the_load_question_shows_the_address_without_its_login() {
    let address = format!("http://{LOGIN}sonda.test:8080");
    let mut environment = derived_environment("nobs-t-asks", Backend::NoFile);
    environment.actions.write = Allow::Ask;
    let sonda = Stack {
        environment: Some(environment),
        ..sonda_at(&address)
    };
    let model = after(
        sonda_opened_among(vec![sonda]),
        &[KeyCode::Char('n'), KeyCode::Char('q'), KeyCode::Enter],
    );
    assert_eq!(model.sonda_address(0), address);

    let rows = lines(&render(model, 100, 30));

    assert_eq!(
        question_rows(&rows).join(" "),
        "load q into the simulator at http://sonda.test:8080? y/n"
    );
    assert_no_login(&rows);
}

#[test]
fn a_service_overview_at_80x24_shows_the_newest_log_line_whole_and_hides_no_row() {
    let rows = lines(&render(services_overview(), 80, 24));

    let screen = rows.join("\n");
    let inside: Vec<&str> = rows
        .iter()
        .filter_map(|row| row.split("││ ").nth(1))
        .map(|row| row.trim_end_matches('│').trim_end())
        .collect();
    let newest = PROMETHEUS_LOG_LINES[2];
    assert!(inside.join(" ").contains(newest), "{screen}");
    assert!(!screen.contains('↓'), "{screen}");
}

#[test]
fn the_link_of_a_port_stands_on_the_row_of_its_port_when_the_blank_rows_have_left() {
    let mut model = services_overview();
    model.set_links(true);

    let buffer = render(model, 80, 24);

    let (_, y) = position(&buffer, "9090 → 9090/tcp", "9090");
    let linked: Vec<u16> = (0..buffer.area.height)
        .filter(|y| {
            (0..buffer.area.width).any(|x| {
                buffer[(x, *y)]
                    .symbol()
                    .starts_with("\x1b]8;;http://localhost:9090\x1b\\")
            })
        })
        .collect();
    assert_eq!(linked, [y], "{}", lines(&buffer).join("\n"));
}

#[test]
fn a_wide_and_low_service_overview_fits_each_of_its_two_columns() {
    let mut model = services_overview();
    let log =
        (1..=5).map(|index| format!("13:42:02 start-{index} {}end-{index}", "word ".repeat(9)));
    model.apply(Update::Logs(0, "prometheus".to_string(), Ok(log.collect())));

    let screen = lines(&render(model, 230, 15)).join("\n");

    for shown in [
        "Last lines",
        "start-5",
        "end-5",
        "Ports",
        "Depends on",
        "● loki  ",
    ] {
        assert!(screen.contains(shown), "{shown}\n{screen}");
    }
    assert!(!screen.contains("start-1"), "{screen}");
    assert!(!screen.contains('↓'), "{screen}");
}

fn row_of(rows: &[String], name: &str) -> usize {
    rows.iter()
        .position(|row| {
            ["●", "○"]
                .iter()
                .any(|mark| row.contains(&format!("{mark} {name} ")))
        })
        .unwrap_or_else(|| panic!("{name} not in\n{}", rows.join("\n")))
}

#[test]
fn the_services_list_counts_the_running_services_in_its_title_and_names_each_role() {
    let rows = lines(&render(services_list(), 150, 30));

    assert!(rows[2].starts_with("╭ services 7 of 8 up ─"), "{}", rows[2]);
    for (name, role) in [
        ("prometheus", "metrics"),
        ("loki", "logs"),
        ("alertmanager", "alerts"),
        ("infrahub-server", "sot"),
        ("prefect-server", "flows"),
        ("sonda-server", "simulator"),
        ("grafana", "grafana"),
    ] {
        let row = &rows[row_of(&rows, name)];
        let left = row.split('│').nth(1).unwrap();
        assert!(
            left.trim_end_matches('›').trim_end().ends_with(role),
            "{row}"
        );
    }
    let telegraf = &rows[row_of(&rows, "telegraf")];
    assert!(telegraf.contains("exited (1)"), "{telegraf}");
    assert!(!telegraf.split('│').nth(1).unwrap().contains("  ROLE"));
}

#[test]
fn a_service_that_needs_attention_has_the_bad_background_and_every_row_its_open_mark() {
    let buffer = render(services_list(), 120, 30);
    let rows = lines(&buffer);
    let bad = theme().chip(Role::Bad).bg;
    let background = |name: &str| {
        let y = u16::try_from(row_of(&rows, name)).unwrap();
        buffer[(10, y)].bg
    };

    for name in ["loki", "telegraf"] {
        assert_eq!(background(name), bad.unwrap(), "{name}");
    }
    assert_eq!(
        background("infrahub-server"),
        theme().chip(Role::Warning).bg.unwrap()
    );
    for name in [
        "prometheus",
        "alertmanager",
        "prefect-server",
        "sonda-server",
    ] {
        assert_eq!(background(name), Color::Reset, "{name}");
    }
    assert_eq!(background("grafana"), theme().selected_row().bg.unwrap());
    for name in ["grafana", "loki", "telegraf"] {
        let left = rows[row_of(&rows, name)]
            .split('│')
            .nth(1)
            .unwrap()
            .to_string();
        assert!(left.ends_with('›'), "{left}");
    }
}

#[test]
fn a_narrower_services_list_drops_the_role_then_the_age_then_the_port() {
    let header = |width: u16| {
        let rows = lines(&render(services_list(), width, 30));
        let y = rows.iter().position(|row| row.contains("SERVICE")).unwrap();
        rows[y]
            .split('│')
            .nth(1)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };

    assert_eq!(header(150), "SERVICE STATE HEALTH PORT AGE ROLE");
    assert_eq!(header(120), "SERVICE STATE HEALTH PORT AGE ROLE");
    assert_eq!(header(100), "SERVICE STATE HEALTH PORT AGE");
    assert_eq!(header(80), "SERVICE STATE HEALTH");
    assert_eq!(header(60), "SERVICE");
}

#[test]
fn every_services_row_shows_its_full_name_and_its_role_word_at_120_columns() {
    let rows = lines(&render(services_list(), 120, 30));
    let left = |name: &str| {
        rows[row_of(&rows, name)]
            .split('│')
            .nth(1)
            .unwrap()
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };

    for (name, role) in [
        ("grafana", "grafana"),
        ("prometheus", "metrics"),
        ("loki", "logs"),
        ("alertmanager", "alerts"),
        ("infrahub-server", "sot"),
        ("prefect-server", "flows"),
        ("sonda-server", "simulator"),
    ] {
        let cells = left(name);
        assert!(cells.contains(&name.to_string()), "{cells:?}");
        assert!(cells.contains(&role.to_string()), "{cells:?}");
    }
}

#[test]
fn the_service_overview_shows_an_address_without_its_login() {
    let mut model = Shell::new(Start {
        urls: Urls {
            grafana: "http://nobs-t-x:nobs-t-not-a-secret@nobs-t-host:3000".to_string(),
            set: vec![status::Service::Grafana],
            ..Urls::defaults()
        },
        ..environment_start(None, vec![stack("autocon5", &[])])
    });
    press(&mut model, KeyCode::Char('2'));
    let listed = r#"{"Service":"grafana","State":"external"}"#;
    model.apply(listing(0, services(listed).unwrap()));

    let screen = lines(&render(model, 120, 30)).join("\n");

    assert!(
        screen.contains("address   http://nobs-t-host:3000"),
        "{screen}"
    );
    assert!(!screen.contains("nobs-t-not-a-secret"), "{screen}");
    assert!(!screen.contains("nobs-t-x"), "{screen}");
}

#[test]
fn an_external_service_shows_external_and_the_probe_health_and_counts_as_up_when_it_answers() {
    let mut model = model(false, false);
    let listed = [
        r#"{"Service":"grafana","State":"external","Publishers":[{"PublishedPort":3000}]}"#,
        r#"{"Service":"loki","State":"external","Publishers":[{"PublishedPort":3100}]}"#,
    ];
    model.apply(listing(0, services(&listed.join("\n")).unwrap()));
    let probes = [("grafana", "ok"), ("loki", "down")].map(|(name, state)| Health {
        service: name.to_string(),
        state: state.to_string(),
    });
    model.apply(Update::Health(0, probes.to_vec()));
    let rows = lines(&render(model, 120, 30));

    assert!(rows[2].starts_with("╭ services 1 of 2 up ─"), "{}", rows[2]);
    let left = |name: &str| {
        rows[row_of(&rows, name)]
            .split('│')
            .nth(1)
            .unwrap()
            .to_string()
    };
    let words = |name: &str| {
        left(name)
            .split_whitespace()
            .skip_while(|cell| *cell == "▌")
            .skip(2)
            .take(4)
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(words("grafana"), "external ● ok 3000");
    assert_eq!(words("loki"), "external ● down 3100");
}

#[test]
fn the_following_logs_frame_is_pinned() {
    golden("logs-following", || logs_model(false));
}

#[test]
fn the_paused_logs_frame_is_pinned() {
    golden("logs-paused", || logs_model(true));
}

#[test]
fn the_logs_with_hidden_lines_frame_is_pinned() {
    golden("logs-hidden", || {
        let mut model = logs_model(false);
        let lines = (0..36).map(|index| format!("13:42:03 level=info msg=\"line {index:02}\""));
        model.apply(Update::Logs(0, "loki".to_string(), Ok(lines.collect())));
        press(&mut model, KeyCode::Char('f'));
        for _ in 0..3 {
            press(&mut model, KeyCode::Char('k'));
        }
        model
    });
}

#[test]
fn the_sonda_frame_is_pinned() {
    golden("sonda", sonda_model);
}

#[test]
fn the_sonda_details_with_the_focus_frame_is_pinned() {
    golden("sonda-lines", || {
        let mut model = sonda_model();
        press(&mut model, KeyCode::Enter);
        model
    });
}

#[test]
fn the_sonda_top_line_ends_at_a_whole_word_and_its_key_row_at_a_whole_hint_at_60_columns() {
    let rows = lines(&render(sonda_model(), 60, 15));

    assert!(
        rows[5].ends_with("││ http://localhost:8085             │"),
        "{}",
        rows[5]
    );
    assert!(
        rows[11].ends_with("││ q quit  r refresh  n load         │"),
        "{}",
        rows[11]
    );
}

fn sonda_failed(error: &str) -> Shell {
    let mut model = sonda_model();
    let at = model.now();
    model.apply(Update::Sonda(data::Update {
        at,
        list: Err(error.to_string()),
        selected: None,
    }));
    model
}

#[test]
fn inside_a_stack_at_60_columns_a_sonda_error_stands_alone_with_its_end_and_its_age() {
    let model = sonda_failed(
        "cannot reach http://localhost:8085/scenarios: io: Connection refused (os error 61)",
    );

    let rows = lines(&render(model, 60, 15));

    assert!(
        rows[5].ends_with("││ … refused (os error 61) (2s ago)  │"),
        "{}",
        rows.join("\n")
    );
}

#[test]
fn a_wide_sonda_top_line_keeps_the_server_the_age_and_a_short_error() {
    let rows = lines(&render(sonda_failed("refused"), 140, 30));

    assert!(
        rows.iter()
            .any(|row| row.contains("││ http://localhost:8085  refreshed 2s ago  refused (2s ago)")),
        "{}",
        rows.join("\n")
    );
}

fn sonda_table_at_60(names: &[&str]) -> Vec<String> {
    let mut model = sonda_model();
    let at = model.now();
    let scenarios: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            format!(
                r#"{{"id":"a{index}","name":"{name}","state":"running","elapsed_secs":12,"degraded":false}}"#
            )
        })
        .collect();
    model.apply(Update::Sonda(data::Update {
        at,
        list: Ok(format!(r#"{{"scenarios":[{}]}}"#, scenarios.join(","))),
        selected: None,
    }));
    let rows = lines(&render(model, 60, 15));
    rows[7..8 + names.len()]
        .iter()
        .map(|row| row.split('│').nth(4).unwrap_or_default().to_string())
        .collect()
}

#[test]
fn inside_a_stack_at_60_columns_the_sonda_table_lets_state_go_before_it_cuts_a_name() {
    let short = sonda_table_at_60(&["cpu", "mem"]);
    assert!(
        short[0].contains("NAME") && short[0].contains("STATE"),
        "{short:?}"
    );
    assert!(
        short[1].contains("cpu") && short[1].contains("running"),
        "{short:?}"
    );

    let middle = sonda_table_at_60(&["interface-flapping", "cpu"]);
    assert!(
        middle[0].contains("NAME") && !middle[0].contains("STATE"),
        "{middle:?}"
    );
    assert!(
        middle[1].contains("interface-flap…") && !middle[1].contains("running"),
        "{middle:?}"
    );

    let long = sonda_table_at_60(&["a-scenario-name-longer-than-the-table"]);
    assert_eq!(long[1].trim_end(), "▌a-scenario-nam… ›", "{long:?}");
}

#[test]
fn the_sonda_key_line_shows_only_with_the_focus_on_the_tabs() {
    let mut off_the_tabs = sonda_model();
    press(&mut off_the_tabs, KeyCode::Esc);

    let on_tabs = lines(&render(sonda_model(), 100, 30)).join("\n");
    let on_list = lines(&render(off_the_tabs, 100, 30)).join("\n");

    assert!(on_tabs.contains("q quit  r refresh"), "{on_tabs}");
    assert!(on_list.contains("Logs   Scenarios "), "{on_list}");
    assert!(!on_list.contains("q quit  r refresh"), "{on_list}");
}

#[test]
fn the_help_frame_is_pinned() {
    golden("help", || pressed('?'));
}

#[test]
fn the_short_help_at_60x15_still_shows_the_up_key() {
    let screen = lines(&render(pressed('?'), 60, 15)).join("\n");
    assert!(screen.contains("  u up "), "{screen}");
    assert!(screen.contains("  a all actions "), "{screen}");
}

#[test]
fn the_lab_help_frame_is_pinned() {
    golden("help-lab", || {
        let mut model = lab_model();
        press(&mut model, KeyCode::Char('?'));
        model
    });
}

#[test]
fn the_devices_help_frame_is_pinned() {
    golden("help-devices", || {
        let mut model = devices_model();
        press(&mut model, KeyCode::Char('?'));
        model
    });
}

#[test]
fn the_error_frame_is_pinned() {
    golden("error", || model(false, true));

    let mut last = model(false, true);
    press(&mut last, KeyCode::Enter);
    for _ in 0..6 {
        press(&mut last, KeyCode::Char('j'));
    }
    let screen = lines(&render(last, 60, 15));

    assert!(
        screen.iter().any(|line| line.contains("▌● sonda")),
        "{}",
        screen.join("\n")
    );
}

#[test]
fn the_devices_frame_is_pinned() {
    golden("devices", devices_model);
}

#[test]
fn the_devices_frame_without_an_answer_of_the_metrics_service_is_pinned() {
    golden("devices-metrics-no-answer", || {
        let mut model = devices_model();
        model.apply(Update::Metrics(Err("refused".to_string())));
        model
    });
}

#[test]
fn the_devices_action_menu_frame_is_pinned() {
    golden("action-menu", || {
        let mut model = devices_model();
        press(&mut model, KeyCode::Char('a'));
        model
    });
}

fn is_key(buffer: &Buffer, at: (u16, u16)) -> bool {
    let key = theme().key();
    Some(buffer[at].fg) == key.fg && buffer[at].modifier.contains(Modifier::BOLD)
}

#[test]
fn the_action_menu_has_a_padding_row_accent_keys_and_the_kind_as_a_chip() {
    let mut model = devices_model();
    press(&mut model, KeyCode::Char('a'));
    let buffer = render(model, 100, 30);

    let title = position(&buffer, "", "╭ actions");
    let padding: String = (title.0 + 1..title.0 + 50)
        .map(|x| buffer[(x, title.1 + 1)].symbol())
        .collect();
    assert!(padding.trim().is_empty(), "{padding}");
    let key = position(&buffer, "││ ", "m  maintenance");
    assert!(is_key(&buffer, key));
    let kind = position(&buffer, "maintenance", "write");
    let chip = theme().chip(Role::Warning);
    assert_eq!(Some(buffer[kind].bg), chip.bg);
    assert_eq!(Some(buffer[(kind.0 - 1, kind.1)].bg), chip.bg);
    let rest = position(&buffer, "maintenance", "· asks first");
    assert_ne!(Some(buffer[rest].bg), chip.bg);
}

#[test]
fn the_help_shows_bold_groups_and_accent_keys_in_both_sizes() {
    let buffer = render(pressed('?'), 100, 30);
    let group = position(&buffer, "│", "move");
    assert!(buffer[group].modifier.contains(Modifier::BOLD));
    assert!(is_key(&buffer, position(&buffer, "│  ", "j/k")));
    let title = position(&buffer, "", "╭ keys");
    assert_eq!(buffer[(title.0 + 2, title.1 + 1)].symbol(), " ");
    assert_eq!(group.1, title.1 + 2);

    let mut model = pressed('?');
    press(&mut model, KeyCode::Char('?'));
    let buffer = render(model, 100, 30);
    let key = position(&buffer, "│", "Tab");
    assert!(is_key(&buffer, key));
}

#[test]
fn the_question_shows_its_yes_and_no_keys_in_the_accent() {
    let mut model = model(false, false);
    press(&mut model, KeyCode::Char('j'));
    press(&mut model, KeyCode::Char('X'));
    let buffer = render(model, 100, 30);
    let keys = position(&buffer, "│ y/n", "y/n");
    assert!(is_key(&buffer, keys));
}

#[test]
fn the_run_title_is_dim_and_a_running_state_is_in_the_accent() {
    let buffer = render(ran(None, false), 100, 30);
    let title = position(&buffer, "", " run  ");
    assert!(buffer[(title.0 + 1, title.1)].modifier.contains(dim()));
    let running = position(&buffer, " run  ", "running");
    assert_eq!(Some(buffer[running].fg), theme().accent().fg);
}

#[test]
fn the_devices_interfaces_frame_is_pinned() {
    golden("devices-interfaces", || on_tab(1));
}

#[test]
fn the_devices_timeline_frame_is_pinned() {
    golden("devices-timeline", || on_tab(2));
}

#[test]
fn the_devices_popup_frame_is_pinned() {
    golden("devices-popup", || {
        let mut model = on_tab(2);
        press(&mut model, KeyCode::Enter);
        model
    });
}

fn entry_beside_the_run_pane() -> Shell {
    let running = after(devices_model(), &[KeyCode::Char('2'), KeyCode::Char('u')]);
    let to_the_entry = [
        KeyCode::Char('1'),
        KeyCode::Enter,
        KeyCode::Char(']'),
        KeyCode::Char(']'),
        KeyCode::Enter,
    ];
    after(answered(running, 2), &to_the_entry)
}

#[test]
fn the_entry_box_beside_the_run_pane_shows_two_rows_of_text() {
    let model = entry_beside_the_run_pane();
    assert!(model.popup() && model.run_pane());

    let screen = lines(&render(model, 60, 15));

    let row_of = |text: &str| {
        screen
            .iter()
            .position(|row| row.contains(text))
            .unwrap_or_else(|| panic!("no {text}\n{}", screen.join("\n")))
    };
    let text_rows = row_of("│   ╰─") - row_of("Esc close ╮") - 1;
    assert_eq!(text_rows, 2, "{}", screen.join("\n"));
    pinned(entry_beside_the_run_pane(), "devices-popup-pane", 60, 15);
}

#[test]
fn the_devices_logs_frame_is_pinned() {
    golden("devices-logs", || on_tab(3));
}

#[test]
fn the_paused_devices_logs_frame_is_pinned() {
    pinned(paused(on_tab(3)), "devices-logs-paused", 60, 15);
}

#[test]
fn at_60_columns_the_logs_row_shows_the_name_beside_following_and_paused() {
    let of_a_service = || {
        let keys = [KeyCode::Char('j'), KeyCode::Enter, KeyCode::Enter];
        let mut model = after(model(false, false), &keys);
        let logs = LOG_LINES.iter().map(|line| line.to_string()).collect();
        model.apply(Update::Logs(0, "prometheus".to_string(), Ok(logs)));
        model
    };
    let views = [
        ("srl1  following", on_tab(3)),
        ("srl1  paused", paused(on_tab(3))),
        ("prometheus  following", of_a_service()),
        ("prometheus  paused", paused(of_a_service())),
    ];
    for (status, model) in views {
        let screen = lines(&render(model, 60, 15));

        let end = format!(" {status}│");
        assert!(screen[3].ends_with(&end), "{}", screen.join("\n"));
        assert!(screen[3].contains(" Logs "), "{}", screen.join("\n"));
    }
}

#[test]
fn the_devices_logs_with_hidden_lines_frame_is_pinned() {
    golden("devices-logs-hidden", || {
        let mut model = on_tab(3);
        let older = (1..=35)
            .map(|index| loki_line(100 + index, 0, &format!("log line {index:02}")))
            .collect();
        model.apply(Update::DeviceLogs("srl1".to_string(), Ok(older)));
        model
    });
}

#[test]
fn the_config_hint_frame_is_pinned() {
    golden("devices-config-hint", || on_lab_tab(2));
}

#[test]
fn the_config_frame_is_pinned() {
    golden("devices-config", config_shown);
}

#[test]
fn the_config_filter_frame_is_pinned() {
    golden("devices-config-filter", || {
        let mut model = config_shown();
        press(&mut model, KeyCode::Char('/'));
        for typed in "entry 1".chars() {
            press(&mut model, KeyCode::Char(typed));
        }
        model
    });
}

const SRL1_INTENDED: &str =
    include_str!("../../tests/fixtures/project-two-node/expected/configs/nobs-t-srl1.cfg");
const SRL1_ON_DEVICE: [&str; 6] = [
    "set / system name host-name nobs-t-srl1",
    "set / interface ethernet-1/1 admin-state enable",
    "set / interface ethernet-1/1 subinterface 0 admin-state enable",
    "set / interface ethernet-1/1 subinterface 0 ipv4 admin-state enable",
    "set / interface ethernet-1/1 subinterface 0 ipv4 address 192.0.2.9/31",
    "set / system information location nobs-t-rack",
];

fn intended(text: Result<&str, Failure>) -> Update {
    Update::Intended(
        ["nobs-t-srl1", "nobs-t-srl2"]
            .map(|name| {
                (
                    name.to_string(),
                    text.clone().map(str::to_string),
                    Some(nobs_core::device::Syntax::SrLinux),
                )
            })
            .into(),
    )
}

fn intended_differs() -> Shell {
    let mut model = lab_devices_model();
    model.apply(intended(Ok(SRL1_INTENDED)));
    press(&mut model, KeyCode::Enter);
    press(&mut model, KeyCode::Char('g'));
    for line in SRL1_ON_DEVICE {
        model.apply(Update::ActionLine(line.to_string()));
    }
    model.apply(Update::ActionEnded(End::Exited(0)));
    press(&mut model, KeyCode::Esc);
    press(&mut model, KeyCode::Char('n'));
    model
}

#[test]
fn the_intended_config_frame_is_pinned() {
    golden("devices-config-intended", || {
        let mut model = on_lab_tab(2);
        model.apply(intended(Ok(SRL1_INTENDED)));
        model
    });
}

#[test]
fn the_intended_config_with_differences_frame_is_pinned() {
    golden("devices-config-differ", intended_differs);
}

#[test]
fn the_config_frame_with_no_template_is_pinned() {
    golden("devices-config-no-template", || {
        let mut model = config_shown();
        model.apply(intended(Err(Failure::NoTemplate(
            "no template for kind nokia_srlinux: expected templates/srl.j2".to_string(),
        ))));
        model
    });
}

#[test]
fn the_intended_config_error_frame_is_pinned() {
    golden("devices-config-error", || {
        let mut model = on_lab_tab(2);
        model.apply(intended(Err(Failure::Other(
            "templates/srl.j2: undefined value: nobs_t_missing (in srl.j2:7)".to_string(),
        ))));
        model
    });
}

#[test]
fn a_plus_line_is_green_and_its_hint_line_is_red() {
    let colour_of = |model: Shell, mark: &str| {
        let buffer = render(model, 100, 30);
        let screen = lines(&buffer);
        let y = screen.iter().position(|row| row.contains(mark)).unwrap();
        let x = screen[y][..screen[y].find(mark).unwrap()].chars().count();
        let (x, y) = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
        (buffer[(x + 2, y)].fg, buffer[(x + 21, y)].fg)
    };
    let mut unmarked = on_lab_tab(2);
    unmarked.apply(intended(Ok(SRL1_INTENDED)));

    assert_eq!(
        colour_of(intended_differs(), "│ +set / interface"),
        (good(), good())
    );
    assert_eq!(
        colour_of(intended_differs(), "│ -set / interface"),
        (bad(), bad())
    );
    assert_eq!(
        colour_of(unmarked, "│  set / system"),
        (Color::Reset, Color::Reset)
    );
}

#[test]
fn the_entry_frame_is_pinned() {
    golden("devices-entry", || {
        let mut model = lab_devices_model();
        press(&mut model, KeyCode::Char('s'));
        for typed in "show version".chars() {
            press(&mut model, KeyCode::Char(typed));
        }
        model
    });
}

#[test]
fn the_login_frames_are_pinned() {
    golden("devices-login-user", || login_prompt(false));
    golden("devices-login-password", || login_prompt(true));
}

#[test]
fn the_lab_logs_tab_line_frame_is_pinned() {
    pinned(on_lab_tab(4), "devices-lab-logs", 60, 15);
}

#[test]
fn the_project_devices_frame_is_pinned() {
    let model = devices_model_in(
        PROJECT_LAB,
        "expected/lab_vars.yml",
        "/home/me/nobs-t-project",
    );
    pinned(model, "devices-project", 100, 30);
}

fn on_lab_interfaces() -> Shell {
    let mut model = lab_devices_model();
    model.apply(Update::Nodes(Ok(vec![
        node("nobs-t-srl1", Some("running")),
        node("nobs-t-srl2", Some("running")),
    ])));
    press(&mut model, KeyCode::Enter);
    press(&mut model, KeyCode::Char(']'));
    model
}

#[test]
fn the_lab_interfaces_frame_is_pinned() {
    golden("devices-interfaces-lab", on_lab_interfaces);
}

#[test]
fn the_flap_question_frame_is_pinned() {
    golden("devices-flap-question", || {
        let mut model = on_lab_interfaces();
        press(&mut model, KeyCode::Char('F'));
        press(&mut model, KeyCode::Enter);
        model
    });
}

#[test]
fn the_flap_form_frame_is_pinned() {
    golden("devices-flap-form", || {
        let mut model = on_lab_interfaces();
        press(&mut model, KeyCode::Char('F'));
        model
    });
}

#[test]
fn the_action_menu_leaves_the_rows_it_acts_on_shown_and_bars_its_chosen_row_across_its_width() {
    for (tab, row) in [(false, "▌  nobs-t-srl1"), (true, "▌ ethernet-1/1")] {
        let mut model = if tab {
            on_lab_interfaces()
        } else {
            let mut model = on_lab_interfaces();
            press(&mut model, KeyCode::Esc);
            model
        };
        press(&mut model, KeyCode::Char('a'));
        let buffer = render(model, 100, 30);
        let screen = lines(&buffer).join("\n");

        let device = position(&buffer, "", "▌  nobs-t-srl1");
        assert_eq!(buffer[device].symbol(), "▌", "{screen}");
        let selected = position(&buffer, "", row);
        let (left, top) = position(&buffer, "", "╭ actions");
        assert!(left > device.0 + 14, "{screen}");
        assert!(top > selected.1, "{row}\n{screen}");

        let chosen = top + 2;
        let bar = theme().selected_row();
        let right = (left + 1..100)
            .find(|x| buffer[(*x, chosen)].symbol() == "│")
            .unwrap();
        for x in [left + 1, right - 2, right - 1] {
            let cell = &buffer[(x, chosen)];
            assert_eq!(cell.symbol(), " ", "{x}\n{screen}");
            assert!(cell.modifier.contains(bar.add_modifier), "{x}\n{screen}");
            assert!(bar.bg.is_none_or(|bg| cell.bg == bg), "{x}\n{screen}");
        }
    }
}

#[test]
fn an_interface_row_names_its_flap_key_in_the_bottom_line() {
    let frame = lines(&render(on_lab_interfaces(), 100, 30));

    let bottom = frame.last().unwrap();
    assert!(bottom.contains("F flap"), "{bottom}");
}

#[test]
fn the_action_menu_of_an_interface_row_frame_is_pinned() {
    golden("action-menu-interface", || {
        let mut model = on_lab_interfaces();
        press(&mut model, KeyCode::Char('a'));
        model
    });
}

#[test]
fn the_action_menu_leaves_a_selected_interface_in_the_lower_half_visible() {
    let mut model = on_lab_interfaces();
    let mut devices = lab_vars_source(&PathBuf::from(BOOK_LAB).join("containerlab/lab_vars.yml"))
        .devices()
        .unwrap();
    let first = devices[0].interfaces[0].clone();
    devices[0].interfaces = (1..=16)
        .map(|number| {
            let mut interface = first.clone();
            interface.name = format!("ethernet-1/{number}");
            interface
        })
        .collect();
    model.apply(Update::Devices(Ok(devices)));
    for _ in 1..16 {
        press(&mut model, KeyCode::Char('j'));
    }
    press(&mut model, KeyCode::Char('a'));
    let shown = lines(&render(model, 100, 30));
    let row = shown
        .iter()
        .position(|line| line.contains("▌ ethernet-1/16"))
        .unwrap_or_else(|| panic!("the selected interface is covered\n{}", shown.join("\n")));
    assert!(row >= 15, "{}", shown.join("\n"));
    assert!(
        shown.iter().any(|line| line.contains("╭ actions")),
        "{}",
        shown.join("\n")
    );
}

#[test]
fn the_flap_refused_frame_is_pinned() {
    golden("devices-flap-refused", || {
        let mut model = on_lab_interfaces();
        let mut devices =
            lab_vars_source(&PathBuf::from(BOOK_LAB).join("containerlab/lab_vars.yml"))
                .devices()
                .unwrap();
        devices[0].interfaces[0].name = "mgmt0".to_string();
        model.apply(Update::Devices(Ok(devices)));
        press(&mut model, KeyCode::Char('F'));
        model
    });
}

#[test]
fn the_lab_devices_help_frame_is_pinned() {
    golden("help-devices-lab", || {
        let mut model = lab_devices_model();
        press(&mut model, KeyCode::Char('?'));
        model
    });
}

fn checked_update(entries: &[(&str, Result<&[&str], &str>)]) -> Update {
    Update::Checked(
        entries
            .iter()
            .map(|(name, fetched)| {
                let fetched = fetched
                    .map(|lines| lines.iter().map(ToString::to_string).collect())
                    .map_err(str::to_string);
                (name.to_string(), fetched)
            })
            .collect(),
    )
}

fn checked_after(model: &mut Shell, update: Update) {
    press(model, KeyCode::Char('G'));
    model.apply(Update::ActionEnded(End::Exited(1)));
    model.apply(update);
    press(model, KeyCode::Esc);
}

fn refused_g(mut model: Shell) -> Shell {
    press(&mut model, KeyCode::Char('g'));
    let refusal = error_line("nobs-t-srl1", &DeviceError::AuthenticationFailed);
    model.apply(Update::ActionLine(refusal));
    model.apply(Update::ActionEnded(End::Exited(1)));
    press(&mut model, KeyCode::Esc);
    model
}

fn checked_differs() -> Shell {
    let mut model = intended_differs();
    let synced: Vec<&str> = SRL1_INTENDED.lines().collect();
    checked_after(
        &mut model,
        checked_update(&[
            ("nobs-t-srl1", Ok(&SRL1_ON_DEVICE)),
            ("nobs-t-srl2", Ok(&synced)),
        ]),
    );
    model
}

fn project_devices() -> Shell {
    devices_model_in(
        PROJECT_LAB,
        "expected/lab_vars.yml",
        "/home/me/nobs-t-project",
    )
}

#[test]
fn the_checked_frame_is_pinned() {
    golden("devices-checked", checked_differs);
}

#[test]
fn the_checking_frame_is_pinned() {
    let mut model = project_devices();
    press(&mut model, KeyCode::Char('G'));
    press(&mut model, KeyCode::Esc);
    later(&mut model, 3);
    pinned(model, "devices-checking", 100, 30);
}

#[test]
fn the_checked_with_a_failed_device_frame_is_pinned() {
    let mut model = project_devices();
    model.apply(intended(Ok(SRL1_INTENDED)));
    let synced: Vec<&str> = SRL1_INTENDED.lines().collect();
    checked_after(
        &mut model,
        checked_update(&[
            ("nobs-t-srl1", Ok(&synced)),
            ("nobs-t-srl2", Err("authentication failed")),
        ]),
    );
    pinned(model, "devices-checked-failed", 100, 30);
}

const SRL2_INTENDED: &str =
    include_str!("../../tests/fixtures/project-two-node/expected/configs/nobs-t-srl2.cfg");

fn push_asked() -> Shell {
    let mut model = project_devices();
    model.apply(Update::Intended(vec![
        (
            "nobs-t-srl1".to_string(),
            Ok(SRL1_INTENDED.to_string()),
            Some(nobs_core::device::Syntax::SrLinux),
        ),
        (
            "nobs-t-srl2".to_string(),
            Ok(SRL2_INTENDED.to_string()),
            Some(nobs_core::device::Syntax::SrLinux),
        ),
    ]));
    let srl1: Vec<&str> = SRL1_INTENDED.lines().take(4).collect();
    let srl2: Vec<&str> = SRL2_INTENDED.lines().take(4).collect();
    model.apply(checked_update(&[
        ("nobs-t-srl1", Ok(&srl1)),
        ("nobs-t-srl2", Ok(&srl2)),
    ]));
    press(&mut model, KeyCode::Char('j'));
    press(&mut model, KeyCode::Char('P'));
    model
}

#[test]
fn the_push_question_frame_is_pinned() {
    golden("devices-push-question", push_asked);
}

#[test]
fn the_pushed_frame_is_pinned() {
    let mut model = push_asked();
    press(&mut model, KeyCode::Char('y'));
    for line in ["nobs-t-srl2  pushed 6 lines", "nobs-t-srl2  in sync"] {
        model.apply(Update::ActionLine(line.to_string()));
    }
    model.apply(Update::ActionEnded(End::Exited(0)));
    let synced: Vec<&str> = SRL2_INTENDED.lines().collect();
    model.apply(checked_update(&[("nobs-t-srl2", Ok(&synced))]));
    press(&mut model, KeyCode::Esc);
    pinned(model, "devices-pushed", 100, 30);
}

#[test]
fn p_changes_no_frame_of_an_environment() {
    let located = || {
        let dir = PathBuf::from(ENV_DIR);
        let lab = locate(&dir, Some(&dir)).unwrap();
        let source = lab_vars_source(Path::new(ENV_ONE));
        let devices = source.devices().unwrap();
        let mut model = model_with(false, false, Some(Arc::new(source)), Some(lab));
        press(&mut model, KeyCode::Char('1'));
        model.apply(Update::Devices(Ok(devices)));
        model
    };
    for build in [located as fn() -> Shell, devices_model] {
        let environment = || {
            let mut model = build();
            model.apply(Update::Intended(vec![(
                "srl1".to_string(),
                Ok(SRL1_INTENDED.to_string()),
                Some(nobs_core::device::Syntax::SrLinux),
            )]));
            model
        };
        for (width, height) in SIZES {
            let mut pressed = environment();
            press(&mut pressed, KeyCode::Char('P'));
            let mut after = lines(&render(pressed, width, height));
            let mut before = lines(&render(environment(), width, height));
            assert_eq!(
                after.pop().unwrap().trim_end(),
                " needs a lab with nodes that nobs reaches over SSH",
                "{width}x{height}"
            );
            before.pop();
            assert_eq!(after, before, "{width}x{height}");
        }
    }
}

#[test]
fn the_config_after_a_failed_g_frame_is_pinned() {
    pinned(
        refused_g(intended_differs()),
        "devices-config-failed",
        100,
        30,
    );
}

#[test]
fn a_check_changes_no_frame_at_60_columns_and_no_frame_of_an_environment() {
    let lab = || {
        let mut model = lab_devices_model();
        model.apply(intended(Ok(SRL1_INTENDED)));
        model
    };
    let mut checked = lab();
    checked.apply(checked_update(&[
        ("nobs-t-srl1", Ok(&SRL1_ON_DEVICE)),
        ("nobs-t-srl2", Err("authentication failed")),
    ]));
    assert_eq!(
        lines(&render(checked, 60, 15)),
        lines(&render(lab(), 60, 15))
    );

    for (width, height) in SIZES {
        let mut environment = devices_model();
        environment.apply(checked_update(&[
            ("srl1", Ok(&SRL1_ON_DEVICE)),
            ("srl2", Ok(&[])),
        ]));
        assert_eq!(
            lines(&render(environment, width, height)),
            lines(&render(devices_model(), width, height)),
            "{width}x{height}"
        );
    }
}

#[test]
fn the_fetch_failed_line_is_red_stands_for_the_hint_before_a_good_fetch_and_shows_with_no_template()
{
    let said = "fetch failed: authentication failed";
    let buffer = render(refused_g(intended_differs()), 100, 30);
    let screen = lines(&buffer);
    let y = screen.iter().position(|row| row.contains(said)).unwrap();
    let x = screen[y][..screen[y].find(said).unwrap()].chars().count();
    let x = u16::try_from(x).unwrap();
    assert_eq!(buffer[(x, u16::try_from(y).unwrap())].fg, bad());

    let mut unfetched = on_lab_tab(2);
    unfetched.apply(intended(Ok(SRL1_INTENDED)));
    let screen = lines(&render(refused_g(unfetched), 100, 30));
    let y = screen
        .iter()
        .position(|row| row.contains("│ intended "))
        .unwrap();
    assert!(
        screen[y + 1].contains(&format!("│ {said} ")),
        "{}",
        screen.join("\n")
    );
    assert!(
        !screen.concat().contains("press g"),
        "{}",
        screen.join("\n")
    );

    let screen = lines(&render(refused_g(on_lab_tab(2)), 100, 30));
    assert!(screen.iter().any(|row| row.contains(&format!("│ {said} "))));
    assert!(
        !screen.concat().contains("press g"),
        "{}",
        screen.join("\n")
    );

    let mut bare = config_shown();
    bare.apply(intended(Err(Failure::NoTemplate(
        "no template for kind nokia_srlinux: expected templates/srl.j2".to_string(),
    ))));
    let screen = lines(&render(refused_g(bare), 100, 30));
    let y = screen
        .iter()
        .position(|row| row.contains("│ fetched "))
        .unwrap();
    assert!(
        screen[y + 1].contains(&format!("│ {said} ")),
        "{}",
        screen.join("\n")
    );
}

const PROMPT: &str = "A:nobs-t-x@nobs-t-srl1# ";

fn key(model: &mut Shell, code: KeyCode, modifiers: KeyModifiers) -> Vec<Command> {
    handle(model, KeyEvent::new(code, modifiers))
}

fn leave(model: &mut Shell) {
    key(model, KeyCode::Char(']'), KeyModifiers::CONTROL);
}

fn opened(model: &mut Shell) -> u64 {
    key(model, KeyCode::Char('t'), KeyModifiers::NONE)
        .into_iter()
        .find_map(|command| match command {
            Command::TermOpen { id, .. } => Some(id),
            _ => None,
        })
        .unwrap()
}

fn shell_output(model: &mut Shell, id: u64, text: &str) {
    model.apply(Update::TermOutput(id, text.as_bytes().to_vec()));
}

fn terminal_with(text: &str) -> (Shell, u64) {
    let mut model = lab_devices_model();
    let id = opened(&mut model);
    shell_output(&mut model, id, text);
    (model, id)
}

fn typing() -> (Shell, u64) {
    terminal_with(&format!(
        "{PROMPT}show version\r\nHostname             : nobs-t-srl1\r\nSoftware Version     : v26.3.3\r\n{PROMPT}"
    ))
}

fn connected() -> Shell {
    let (mut model, _) = typing();
    leave(&mut model);
    model
}

fn closed_with(code: i32, last: &str) -> Shell {
    let (mut model, id) = typing();
    shell_output(&mut model, id, last);
    model.apply(Update::TermEnded(id, code));
    model
}

fn lab_device(name: &str) -> Device {
    Device {
        name: name.to_string(),
        kind: None,
        site: None,
        role: None,
        asn: None,
        maintenance: false,
        interfaces: Vec::new(),
        sessions: Vec::new(),
    }
}

fn limited() -> Shell {
    let mut model = lab_devices_model();
    let names = (1..=5).map(|index| lab_device(&format!("nobs-t-srl{index}")));
    model.apply(Update::Devices(Ok(names.collect())));
    for _ in 0..5 {
        let id = opened(&mut model);
        shell_output(&mut model, id, PROMPT);
        leave(&mut model);
        press(&mut model, KeyCode::Esc);
        press(&mut model, KeyCode::Char('j'));
    }
    for _ in 0..5 {
        press(&mut model, KeyCode::Char('k'));
    }
    press(&mut model, KeyCode::Enter);
    for _ in 0..5 {
        press(&mut model, KeyCode::Char(']'));
    }
    model
}

#[test]
fn the_terminal_hint_frame_is_pinned() {
    golden("devices-terminal-hint", || on_lab_tab(5));
}

#[test]
fn the_terminal_connecting_frame_is_pinned() {
    golden("devices-terminal-connecting", || {
        let mut model = lab_devices_model();
        opened(&mut model);
        model
    });
}

#[test]
fn the_terminal_typing_frame_is_pinned() {
    golden("devices-terminal-typing", || typing().0);
}

#[test]
fn the_terminal_connected_frame_is_pinned() {
    golden("devices-terminal-connected", connected);
}

#[test]
fn the_terminal_scrolled_up_frame_is_pinned() {
    golden("devices-terminal-up", || {
        let lines: String = (1..=40)
            .map(|line| format!("nobs-t-line {line:02}\r\n"))
            .collect();
        let (mut model, _) = terminal_with(&format!("{lines}{PROMPT}"));
        leave(&mut model);
        for _ in 0..3 {
            press(&mut model, KeyCode::Char('k'));
        }
        model
    });
}

#[test]
fn the_terminal_ended_frame_is_pinned() {
    golden("devices-terminal-ended", || closed_with(0, "quit\r\n"));
}

#[test]
fn the_terminal_exit_frame_is_pinned() {
    golden("devices-terminal-exit", || {
        closed_with(
            1,
            "\r\nnobs: ssh nobs-t-srl1: the device sent no exit status\r\n",
        )
    });
}

#[test]
fn the_terminal_closed_by_you_frame_is_pinned() {
    golden("devices-terminal-by-you", || {
        let mut model = connected();
        press(&mut model, KeyCode::Char('c'));
        model
    });
}

#[test]
fn the_terminal_limit_frame_is_pinned() {
    golden("devices-terminal-limit", limited);
}

#[test]
fn the_terminal_quit_question_frame_is_pinned() {
    golden("devices-terminal-quit", || {
        let mut model = connected();
        press(&mut model, KeyCode::Char('q'));
        model
    });
}

#[test]
fn the_terminal_login_question_frame_is_pinned() {
    golden("devices-terminal-login", || {
        let mut model =
            devices_model_finding(BOOK_LAB, "containerlab/lab_vars.yml", LAB_DIR, |_| None);
        press(&mut model, KeyCode::Enter);
        for _ in 0..5 {
            press(&mut model, KeyCode::Char(']'));
        }
        press(&mut model, KeyCode::Char('t'));
        model
    });
}

#[test]
fn the_mark_frame_is_pinned() {
    golden("devices-mark", || {
        let mut model = connected();
        press(&mut model, KeyCode::Esc);
        press(&mut model, KeyCode::Char('j'));
        let id = opened(&mut model);
        shell_output(&mut model, id, "A:nobs-t-x@nobs-t-srl2# ");
        model.apply(Update::TermEnded(id, 0));
        press(&mut model, KeyCode::Esc);
        model
    });
}

fn environment_down() -> Shell {
    stack_down(environment_unpolled())
}

fn stack_down(mut model: Shell) -> Shell {
    let names: Vec<&str> = status::SERVICES.iter().map(|row| row.compose).collect();
    model.apply(Update::Services(0, defined(&names), Ok(Vec::new())));
    model
}

fn environment_unpolled() -> Shell {
    let source = lab_vars_source(Path::new(ENV_ONE));
    let mut model = Shell::new(Start {
        chooser: false,
        source: Some(Arc::new(source)),
        source_service: Some(status::Service::Sot),
        ..begin(
            Some(autocon5()),
            vec![stack("autocon5", &[])],
            Workbench::Devices,
        )
    });
    model.tick(Instant::now(), clock(), (80, 24));
    model
}

#[test]
fn the_environment_with_its_stack_down_frame_is_pinned() {
    golden("devices-environment-down", environment_down);
}

fn without_a_compose_file() -> Shell {
    let dir = PathBuf::from(PROJECT_LAB);
    let mut lab = locate(&dir, Some(&dir)).unwrap();
    let mut chapters = stacks(Some(&lab), Vec::new()).unwrap();
    for chapter in &mut chapters {
        chapter.path = PathBuf::from("/home/me/nobs-t-project");
    }
    let backend = Some(lab.environment().sot.backend);
    lab.dir = PathBuf::from("/home/me/nobs-t-project");
    let mut model = Shell::new(Start {
        chooser: false,
        backend,
        ..begin(Some(lab), chapters, Workbench::Services)
    });
    model.tick(Instant::now(), clock(), (80, 24));
    model.apply(Update::Services(0, defined(&[]), Ok(Vec::new())));
    model
}

#[test]
fn the_services_frame_of_a_lab_without_a_compose_file_is_pinned() {
    golden("services-no-compose", without_a_compose_file);
}

#[test]
fn the_help_frame_of_a_lab_without_a_compose_file_is_pinned() {
    golden("help-no-compose", || {
        let mut model = without_a_compose_file();
        press(&mut model, KeyCode::Char('?'));
        model
    });
}

#[test]
fn a_lab_without_a_compose_file_says_it_has_no_services_and_shows_no_ps_red_line() {
    let screen = lines(&render(without_a_compose_file(), 100, 30));

    assert!(
        screen
            .iter()
            .any(|line| line.contains("no services in this environment")),
        "{}",
        screen.join("\n")
    );
    assert!(
        !screen.iter().any(|line| line.starts_with(" ps ")),
        "{}",
        screen.join("\n")
    );
}

#[test]
fn a_lab_without_a_compose_file_draws_no_tab_line_and_its_tab_keys_do_nothing() {
    let after = |keys: &[KeyCode]| {
        let mut model = without_a_compose_file();
        for key in keys {
            press(&mut model, *key);
        }
        assert_eq!(model.focus(), Focus::Tabs);
        lines(&render(model, 100, 30))
    };
    let focused = after(&[KeyCode::Enter]);
    let stepped = after(&[KeyCode::Enter, KeyCode::Char(']')]);
    let back = after(&[KeyCode::Enter, KeyCode::Char('[')]);

    let shown = focused.join("\n");
    assert!(shown.contains("no services in this environment"), "{shown}");
    assert!(!shown.contains(" Overview "), "{shown}");
    assert!(!shown.contains("[ ] tab"), "{shown}");
    let above = |screen: &[String]| screen[..screen.len() - 1].to_vec();
    assert_eq!(
        [above(&stepped), above(&back)],
        [above(&focused), above(&focused)]
    );
    for screen in [&stepped, &back] {
        let bottom = screen.last().unwrap();
        assert!(
            bottom.contains("[ ] change the tab where there are tabs"),
            "{bottom}"
        );
    }
}

const STATES: [Reach; 5] = [
    Reach::Unknown,
    Reach::NotInLab,
    Reach::StackDown,
    Reach::Answers,
    Reach::NoAnswer,
];

fn shown_rows() -> impl Iterator<Item = &'static status::Row> {
    status::SERVICES
        .iter()
        .filter(|row| row.service != status::Service::Grafana)
}

fn answers_of(
    service: status::Service,
    devices: Vec<nobs_core::sot::Device>,
    at: Instant,
) -> Vec<Update> {
    let srl1 = || "srl1".to_string();
    match service {
        status::Service::Metrics => vec![Update::Metrics(Ok(metrics()))],
        status::Service::Alerts => vec![Update::Alerts(Ok(alerts()))],
        status::Service::Logs => vec![
            Update::DeviceLogs(srl1(), Ok(device_logs())),
            Update::Rcas(srl1(), Ok(rcas())),
        ],
        status::Service::Flows => vec![Update::FlowRuns(Ok(flow_runs()))],
        status::Service::Sot => vec![Update::Devices(Ok(devices))],
        status::Service::Sonda => vec![Update::Sonda(data::Update {
            at,
            list: Ok(SCENARIOS.to_string()),
            selected: None,
        })],
        status::Service::Grafana => Vec::new(),
    }
}

fn failure_of(service: status::Service, at: Instant) -> Update {
    let text = "cannot reach http://localhost:1: connection refused".to_string();
    match service {
        status::Service::Metrics => Update::Metrics(Err(text)),
        status::Service::Alerts => Update::Alerts(Err(text)),
        status::Service::Logs => Update::DeviceLogs("srl1".to_string(), Err(text)),
        status::Service::Flows => Update::FlowRuns(Err(text)),
        status::Service::Sot => Update::Devices(Err(text)),
        status::Service::Sonda | status::Service::Grafana => Update::Sonda(data::Update {
            at,
            list: Err(text),
            selected: None,
        }),
    }
}

fn lab_where(row: &status::Row, reach: Reach) -> Shell {
    let source = lab_vars_source(Path::new(ENV_ONE));
    let devices = source.devices().unwrap();
    let sot = row.service == status::Service::Sot;
    let mut model = Shell::new(Start {
        chooser: false,
        source: Some(Arc::new(source)),
        source_service: sot.then_some(row.service),
        ..begin(None, vec![stack("ws", &[])], Workbench::Services)
    });
    model.tick(Instant::now(), clock(), (80, 24));
    match reach {
        Reach::Unknown => {}
        Reach::NotInLab => {
            model.apply(Update::Services(0, defined(&[]), Ok(Vec::new())));
        }
        Reach::StackDown => {
            model.apply(Update::Services(0, defined(&[row.compose]), Ok(Vec::new())));
        }
        Reach::Answers | Reach::NoAnswer => {
            model.apply(listing(
                0,
                ps(&[(row.compose, "running", 1, "1 second ago")]),
            ));
        }
    }
    model.apply(Update::Health(
        0,
        vec![Health {
            service: row.compose.to_string(),
            state: "ok".to_string(),
        }],
    ));
    if !sot {
        model.apply(Update::Devices(Ok(devices.clone())));
    }
    let at = model.now();
    if reach == Reach::Answers || (reach == Reach::NoAnswer && !sot) {
        for update in answers_of(row.service, devices, at) {
            model.apply(update);
        }
    }
    if reach != Reach::Answers {
        model.apply(failure_of(row.service, at));
    }
    model
}

fn places(row: &status::Row, reach: Reach) -> Vec<String> {
    let mut model = lab_where(row, reach);
    press(&mut model, KeyCode::Char('1'));
    let mut screens = vec![lines(&render(model, 100, 30)).join("\n")];
    for presses in 0..5 {
        let mut model = lab_where(row, reach);
        press(&mut model, KeyCode::Char('1'));
        press(&mut model, KeyCode::Enter);
        for _ in 0..presses {
            press(&mut model, KeyCode::Char(']'));
        }
        screens.push(lines(&render(model, 100, 30)).join("\n"));
    }
    for presses in 0..3 {
        let mut model = lab_where(row, reach);
        press(&mut model, KeyCode::Enter);
        for _ in 0..presses {
            press(&mut model, KeyCode::Char(']'));
        }
        screens.push(lines(&render(model, 100, 30)).join("\n"));
    }
    screens
}

fn panes_of(line: &str) -> Vec<&str> {
    line.split('│').collect()
}

fn cells_after<'a>(screen: &'a str, pane: usize, first: &str) -> Vec<&'a str> {
    screen
        .lines()
        .filter_map(|line| panes_of(line).get(pane).copied())
        .map(|text| {
            text.split_whitespace()
                .filter(|cell| *cell != "▌")
                .collect::<Vec<_>>()
        })
        .find(|cells| {
            cells.iter().any(|cell| {
                let cell = cell.trim_start_matches('>');
                cell == first
                    || cell
                        .strip_suffix('…')
                        .is_some_and(|kept| first.starts_with(kept))
            })
        })
        .unwrap_or_default()
}

fn unmarked(cells: Vec<&str>) -> Vec<&str> {
    cells
        .into_iter()
        .filter(|cell| !["●", "○", "▲"].contains(cell))
        .collect()
}

fn value(reach: Reach, answered: &'static str) -> &'static str {
    match reach {
        Reach::Answers => answered,
        Reach::NoAnswer => "?",
        Reach::Unknown | Reach::NotInLab | Reach::StackDown => "—",
    }
}

#[test]
fn one_state_drives_every_place_that_shows_the_data_of_a_service() {
    for row in shown_rows() {
        for reach in STATES {
            let screens = places(row, reach);
            let all = screens.join("\n");
            let label = format!("{} {reach:?}\n{all}", row.word);
            let no_word = format!("no {} in this environment", row.word);
            match reach {
                Reach::NotInLab if row.service == status::Service::Sonda => {}
                Reach::NotInLab => assert!(all.contains(&no_word), "{label}"),
                Reach::StackDown => assert!(all.contains("the environment is down"), "{label}"),
                Reach::Unknown | Reach::Answers | Reach::NoAnswer => {
                    assert!(!all.contains(&no_word), "{label}");
                    assert!(!all.contains("the environment is down"), "{label}");
                }
            }
            let red = format!(" {}: ", row.word);
            let red_line = all.lines().any(|line| line.starts_with(&red));
            let failed = reach == Reach::NoAnswer && row.service != status::Service::Sonda;
            assert_eq!(red_line, failed, "{label}");
            let services = screens[screens.len() - 3..]
                .iter()
                .find(|screen| screen.contains(" SERVICE ") || screen.contains(" Overview   Logs"))
                .map_or("", String::as_str);
            assert_eq!(services.is_empty(), reach == Reach::NotInLab, "{label}");
            let checked = match reach {
                Reach::Answers | Reach::NoAnswer => Some("ok"),
                Reach::StackDown => Some("—"),
                Reach::Unknown | Reach::NotInLab => None,
            };
            let health_cell = cells_after(services, 1, row.compose).get(4).copied();
            assert_eq!(health_cell, checked, "{} {reach:?}\n{services}", row.word);
            let answered = reach == Reach::Answers;
            let list = &screens[0];
            match row.service {
                status::Service::Metrics => {
                    let health = unmarked(cells_after(list, 1, "srl1")).get(2).copied();
                    let word = match reach {
                        Reach::NoAnswer => "unknown",
                        reach => value(reach, "degraded"),
                    };
                    assert_eq!(health, Some(word), "{label}");
                    let bgp = cells_after(list, 3, "10.1.2.2").get(3).copied();
                    let found = matches!(reach, Reach::Answers | Reach::NoAnswer);
                    assert_eq!(bgp, found.then(|| value(reach, "up")), "{label}");
                    let interface = unmarked(cells_after(&all, 3, "ethernet-1/1"));
                    let states = (interface.get(2).copied(), interface.get(5).copied());
                    let up = Some(value(reach, "up"));
                    assert_eq!(states, (up, up), "{label}");
                }
                status::Service::Alerts => {
                    let cells = unmarked(cells_after(list, 1, "srl1"));
                    assert_eq!(cells.get(4).copied(), Some(value(reach, "1")), "{label}");
                    let title = format!(" alerts {} ", value(reach, "2"));
                    assert!(list.contains(&title), "{label}");
                    let rows: Vec<&str> = list
                        .lines()
                        .filter_map(|line| panes_of(line).get(3).copied())
                        .collect();
                    let shown = rows
                        .iter()
                        .position(|row| row.trim() == "Alerts")
                        .and_then(|at| rows[at + 1].split_whitespace().find(|cell| *cell != "▲"));
                    assert_eq!(shown, Some(value(reach, "BgpSessionNotUp")), "{label}");
                    let alert_row = list.lines().any(|line| {
                        panes_of(line).get(1).is_some_and(|pane| {
                            pane.contains("BgpSessionNotUp ") && pane.contains(" srl1 ")
                        })
                    });
                    assert_eq!(alert_row, answered, "{label}");
                    let timeline_row = all.lines().any(|line| {
                        line.split_whitespace()
                            .collect::<Vec<_>>()
                            .windows(2)
                            .any(|pair| pair == ["alert", "BgpSessionNotUp"])
                    });
                    assert_eq!(timeline_row, answered, "{label}");
                }
                status::Service::Logs => {
                    assert_eq!(all.contains("state changed to idle"), answered, "{label}");
                    assert_eq!(all.contains("AI RCA"), answered, "{label}");
                }
                status::Service::Flows => {
                    assert_eq!(all.contains("evidence | srl1"), answered, "{label}");
                }
                status::Service::Sot => {
                    assert_eq!(
                        !cells_after(list, 1, "srl1").is_empty(),
                        answered,
                        "{label}"
                    );
                    let waiting = matches!(reach, Reach::Unknown | Reach::NoAnswer);
                    assert_eq!(list.contains("no answer yet"), waiting, "{label}");
                }
                status::Service::Sonda => {
                    let sonda = &screens[screens.len() - 3..].join("\n");
                    let kept = matches!(reach, Reach::Answers | Reach::NoAnswer);
                    let marked = sonda.contains("▌ cpu") || sonda.contains("▌cpu");
                    assert_eq!(marked, kept, "{label}");
                    let refused = sonda.contains("connection refused");
                    assert_eq!(refused, reach == Reach::NoAnswer, "{label}");
                }
                status::Service::Grafana => {}
            }
        }
    }
}

const TOOLS: [&str; 4] = ["prometheus", "loki", "alertmanager", "prefect"];

fn tools_not_named_as_real_things(line: &str) -> Vec<&'static str> {
    let lower = line.to_lowercase();
    TOOLS
        .iter()
        .flat_map(|tool| lower.match_indices(tool).map(|(at, _)| (at, *tool)))
        .filter(|(at, tool)| {
            let (before, after) = (&lower[..*at], &lower[at + tool.len()..]);
            let after = after.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '-');
            let cut = after.starts_with('…');
            let after = after.trim_start_matches('…');
            let service_row = before.trim_end_matches([' ', '>', '●', '○']).ends_with('│')
                && (after.starts_with("  ") || (cut && after.starts_with(' ')));
            let followed = after.starts_with("  following") || after.starts_with("  paused");
            let log_line = before.contains("msg=\"");
            let title = before.ends_with("╭ ") && after.starts_with(" ─");
            let image = before.ends_with('/');
            let dependency = before.ends_with("● ") || before.ends_with("○ ");
            !(service_row || followed || log_line || title || image || dependency)
        })
        .map(|(_, tool)| tool)
        .collect()
}

fn tools_named_off_the_dim_line(frame: &str) -> Vec<String> {
    frame
        .lines()
        .enumerate()
        .filter(|(row, _)| *row != 1)
        .flat_map(|(_, line)| {
            tools_not_named_as_real_things(line)
                .into_iter()
                .map(move |tool| format!("{tool}: {line}"))
        })
        .collect()
}

#[test]
fn no_frame_and_no_red_line_names_a_tool_except_as_the_name_of_a_real_thing() {
    let mut found = Vec::new();
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        for named in tools_named_off_the_dim_line(&fs::read_to_string(&path).unwrap()) {
            found.push(format!("{} {named}", path.display()));
        }
    }
    for row in shown_rows() {
        for reach in STATES {
            for screen in places(row, reach) {
                for named in tools_named_off_the_dim_line(&screen) {
                    found.push(format!("{} {reach:?} {named}", row.word));
                }
            }
        }
    }

    assert!(found.is_empty(), "{}", found.join("\n"));
}

fn holds_picture(frame: &[&str], picture: &[&str]) -> bool {
    frame.windows(picture.len()).any(|rows| {
        rows[0].match_indices(picture[0]).any(|(at, _)| {
            let left = rows[0][..at].chars().count();
            rows.iter().zip(picture).all(|(row, line)| {
                let shown: String = row.chars().skip(left).collect();
                shown
                    .strip_prefix(line)
                    .is_some_and(|rest| rest.chars().all(|sign| " │╭╮╰╯├┤─".contains(sign)))
            })
        })
    })
}

#[test]
fn every_picture_of_the_screen_in_the_guide_is_a_frame_or_a_part_of_one() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let frames: Vec<String> = fs::read_dir(folder.join("tests/golden"))
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    let frames: Vec<Vec<&str>> = frames.iter().map(|text| text.lines().collect()).collect();
    let guide = fs::read_to_string(folder.join("../README.md")).unwrap();
    let guide: Vec<&str> = guide.lines().map(str::trim_end).collect();
    let (mut whole, mut parts, mut wrong) = (0, 0, Vec::new());
    for block in guide
        .split(|line| line.starts_with("```"))
        .skip(1)
        .step_by(2)
    {
        let Some(first) = block.first() else {
            continue;
        };
        let header = first.starts_with(" nobs ");
        let found = if header && block.len() > 2 {
            whole += 1;
            frames.iter().any(|frame| frame == block)
        } else if header || first.starts_with('╭') || first.ends_with("a actions  ? help") {
            parts += 1;
            frames.iter().any(|frame| holds_picture(frame, block))
        } else {
            continue;
        };
        if !found {
            wrong.push(block.join("\n"));
        }
    }

    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    assert!(whole >= 5 && parts >= 10, "{whole} whole, {parts} parts");
}

#[test]
fn a_tool_name_may_stand_on_the_dim_line_and_nowhere_else_in_a_frame() {
    let named = " metrics Prometheus · logs Loki · alerts Alertmanager";
    let header = " nobs   environment autocon5   3 obs";
    let body = "│ BgpSessionNotUp  srl1    warning   ▲ firing │";

    assert_eq!(
        tools_named_off_the_dim_line(&[header, named, body].join("\n")),
        Vec::<String>::new()
    );
    assert_eq!(
        tools_named_off_the_dim_line(&[header, body, named].join("\n")),
        [
            format!("prometheus: {named}"),
            format!("loki: {named}"),
            format!("alertmanager: {named}"),
        ]
    );
    assert_eq!(
        tools_named_off_the_dim_line(&[named, header, body].join("\n")).len(),
        3
    );
}

#[test]
fn the_lab_frame_is_pinned() {
    golden("lab", || {
        let mut model = deployed(End::Exited(0));
        press(&mut model, KeyCode::Esc);
        model
    });
}

#[test]
fn the_lab_overview_has_headed_sections_node_state_words_and_a_bold_node_count() {
    let mut model = deployed(End::Exited(0));
    press(&mut model, KeyCode::Esc);
    let buffer = render(model, 100, 30);
    let screen = lines(&buffer).join("\n");
    for heading in ["Chapter", "Nodes", "Services", "Last run"] {
        let (x, y) = position(&buffer, "││", &format!(" {heading} "));
        assert!(
            buffer[(x + 1, y)]
                .modifier
                .contains(ratatui::style::Modifier::BOLD),
            "{heading}\n{screen}"
        );
    }
    assert!(
        screen.contains("○ nobs-t-srl2  nokia_srlinux  absent"),
        "{screen}"
    );
    let (x, y) = position(&buffer, " Nodes ", "1 of 2 running");
    assert!(
        buffer[(x, y)]
            .modifier
            .contains(ratatui::style::Modifier::BOLD),
        "{screen}"
    );
}

#[test]
fn the_lab_overview_with_the_focus_frame_is_pinned() {
    golden("lab-lines", || {
        let mut model = lab_model();
        press(&mut model, KeyCode::Tab);
        press(&mut model, KeyCode::Tab);
        model
    });
}

fn bench_in(dir: &Path) -> Shell {
    let lab = locate(dir, Some(dir)).unwrap();
    let stacks = stacks(Some(&lab), Vec::new()).unwrap();
    let mut model = Shell::new(Start {
        chooser: false,
        ..begin(Some(lab), stacks, Workbench::Lab)
    });
    model.tick(Instant::now(), clock(), (80, 24));
    model
}

fn project_bench() -> Shell {
    bench_in(Path::new(PROJECT_LAB))
}

fn topology_bench() -> Shell {
    let dir = PathBuf::from("/home/me/hand-written");
    let topology = dir.join("containerlab/lab.clab.yml");
    let stack = Stack {
        name: "hand-written".to_string(),
        kind: StackKind::Lab,
        compose: dir.join("docker-compose.yml"),
        path: dir.clone(),
        project: None,
        env: Default::default(),
        shows_sonda: false,
        environment: None,
        refused: None,
    };
    let lab = Located {
        dir,
        kind: Kind::LabcliLab,
    };
    let mut model = Shell::new(Start {
        chooser: false,
        backend: Some(Backend::File {
            path: PathBuf::from("containerlab/lab.clab.yml"),
        }),
        nodes: Some(Nodes::Topology),
        topology: Some(topology),
        ..begin(Some(lab), vec![stack], Workbench::Lab)
    });
    model.tick(Instant::now(), clock(), (80, 24));
    model
}

fn two_nodes(state: Option<&str>) -> Update {
    Update::Nodes(Ok(vec![
        node("nobs-t-srl1", state),
        node("nobs-t-srl2", state),
    ]))
}

fn project_with(files: Rendered, state: Option<&str>) -> Shell {
    let mut model = project_bench();
    model.apply(two_nodes(state));
    model.apply(Update::Files(files));
    model
}

fn project_new() -> Shell {
    let mut model = project_bench();
    model.apply(Update::Nodes(Ok(Vec::new())));
    model.apply(Update::Files(Rendered::NotRendered));
    model
}

fn acted(mut model: Shell, keys: &[KeyCode], seconds: u64, then: [Update; 2]) -> Shell {
    for key in keys {
        press(&mut model, *key);
    }
    later(&mut model, seconds);
    model.apply(Update::ActionEnded(End::Exited(0)));
    for update in then {
        model.apply(update);
    }
    press(&mut model, KeyCode::Esc);
    model
}

#[test]
fn the_lab_frames_of_a_project_folder_are_pinned() {
    use KeyCode::Char;
    golden("lab-project-new", project_new);
    golden("lab-project", || {
        let rendered = [two_nodes(None), Update::Files(Rendered::AsRendered)];
        acted(project_new(), &[Char('R'), Char('y')], 2, rendered)
    });
    golden("lab-project-differ", || {
        project_with(Rendered::Differ { count: 1, of: 4 }, None)
    });
    golden("lab-project-running", || {
        let deployed = [
            two_nodes(Some("running")),
            Update::Files(Rendered::AsRendered),
        ];
        let model = project_with(Rendered::AsRendered, None);
        acted(model, &[Char('D'), Char('y')], 48, deployed)
    });
}

#[test]
fn the_lab_frame_of_a_folder_with_only_a_topology_is_pinned() {
    use KeyCode::Char;
    golden("lab-topology", || {
        let mut model = topology_bench();
        model.apply(two_nodes(None));
        let deployed = [two_nodes(None), two_nodes(Some("running"))];
        acted(model, &[Char('D'), Char('y')], 30, deployed)
    });
}

#[test]
fn a_folder_with_only_a_topology_has_services_without_a_compose_file_and_its_devices() {
    let mut services = topology_bench();
    services.apply(Update::Services(0, defined(&[]), Ok(Vec::new())));
    press(&mut services, KeyCode::Char('2'));
    let mut devices = topology_bench();
    press(&mut devices, KeyCode::Char('1'));

    let services = lines(&render(services, 100, 30));
    let devices = lines(&render(devices, 100, 30));
    let mut wide = topology_bench();
    press(&mut wide, KeyCode::Char('1'));
    let wide = lines(&render(wide, 120, 30));

    let shown = services.join("\n");
    assert!(
        services[0].contains("   1 devices   2 services   3 lab   4 obs "),
        "{shown}"
    );
    assert!(
        services[1].starts_with(" hand-written › services › overview  ·  services · "),
        "{shown}"
    );
    assert!(shown.contains("no services in this environment"), "{shown}");
    let shown = devices.join("\n");
    assert!(
        devices[0].contains("   1 devices   2 services   3 lab   4 obs "),
        "{shown}"
    );
    assert!(
        wide[1].starts_with(" hand-written › devices › overview  ·  file "),
        "{}",
        wide[1]
    );
    assert!(shown.contains(" devices 0 "), "{shown}");
}

#[test]
fn the_lab_help_frame_of_a_project_folder_is_pinned() {
    golden("help-lab-project", || {
        let mut model = project_new();
        press(&mut model, KeyCode::Char('?'));
        model
    });
}

#[test]
fn an_error_of_the_project_file_is_said_in_the_files_line_and_the_nodes_still_show() {
    let error = Rendered::Error("no template for nobs-t-srl1".to_string());
    let screen = lines(&render(project_with(error, Some("running")), 60, 15)).join("\n");
    let waiting = lines(&render(project_bench(), 60, 15)).join("\n");

    assert!(
        screen.contains("│ files     error: no template for …│"),
        "{screen}"
    );
    assert!(screen.contains("nobs-t-srl1 ● runni…│"), "{screen}");
    assert!(screen.contains("│ Nodes   2 of 2 running"), "{screen}");
    assert!(waiting.contains("│ files     ?"), "{waiting}");
}

#[test]
fn a_narrow_run_title_cuts_its_command_to_keep_its_time_whole_and_a_gap_before_the_hint() {
    let mut folded = deployed_after(120, End::Exited(0));
    press(&mut folded, KeyCode::Esc);

    pinned(deployed_after(120, End::Exited(0)), "run-long-time", 60, 15);
    pinned(folded, "run-long-time-folded", 60, 15);
}

#[test]
fn the_run_pane_frame_is_pinned() {
    golden("run-pane", || pressed('o'));
}

#[test]
fn the_running_action_frames_are_pinned() {
    golden("run-running", || ran(None, false));
    golden("run-running-folded", || ran(None, true));
}

#[test]
fn the_finished_action_frames_are_pinned() {
    golden("run-exit-0", || ran(Some(End::Exited(0)), false));
    golden("run-exit-0-folded", || ran(Some(End::Exited(0)), true));
}

#[test]
fn the_failed_action_frames_are_pinned() {
    golden("run-exit-1", || ran(Some(End::Exited(1)), false));
    golden("run-exit-1-folded", || ran(Some(End::Exited(1)), true));
}

#[test]
fn the_run_pane_with_the_focus_frames_are_pinned() {
    let over = |width, height| focused(answered(ran(None, false), 38), width, height);
    golden_at("run-focus-short", |width, height| {
        let up = [KeyCode::Char('u'), KeyCode::Char('y')];
        focused(answered(after(model(false, false), &up), 1), width, height)
    });
    golden_at("run-focus-fits", |width, height| {
        focused(answered(ran(None, false), 12), width, height)
    });
    golden_at("run-focus-over", over);
    golden_at("run-focus-moved", |width, height| {
        scrolled(over(width, height), 3, width, height)
    });
    golden_at("run-focus-top", |width, height| {
        let mut model = scrolled(over(width, height), 50, width, height);
        press(&mut model, KeyCode::Char('j'));
        settled(&mut model, width, height);
        scrolled(model, 1, width, height)
    });
}

#[test]
fn other_workbenches_draw_above_a_run_pane_with_the_focus() {
    use KeyCode::{Char, Enter};
    let lab = answered(after(lab_model(), &[Char('D'), Char('y')]), 9);
    let typed: Vec<KeyCode> = [Char('s')]
        .into_iter()
        .chain("show version".chars().map(Char))
        .chain([Enter])
        .collect();
    let devices = answered(after(lab_devices_model(), &typed), 6);

    pinned(focused(lab, 100, 30), "run-focus-lab", 100, 30);
    pinned(focused(devices, 60, 15), "run-focus-devices", 60, 15);
}

#[test]
fn the_help_frame_with_the_run_pane_drawn_is_pinned() {
    golden_at("help-run", |width, height| {
        let mut model = ran(Some(End::Exited(0)), false);
        settled(&mut model, width, height);
        press(&mut model, KeyCode::Char('?'));
        model
    });
}

#[test]
fn an_action_that_did_not_stop_is_red_on_its_title_and_last_line_and_marks_its_row() {
    pinned(not_stopped(), "run-not-stopped", 100, 30);

    let buffer = render(not_stopped(), 100, 30);
    let (x, y) = position(&buffer, " run  autocon5 up", "not stopped");
    assert_eq!(buffer[(x, y)].fg, bad());
    assert!(row_has_no_green(&buffer, y));
    let (x, y) = position(&buffer, "nobs: the action did not stop", "nobs:");
    assert_eq!(buffer[(x, y)].fg, bad());
    let mut chooser = not_stopped();
    press(&mut chooser, KeyCode::Char('e'));
    let rows = lines(&render(chooser, 100, 30));
    assert!(
        rows.iter().any(|line| line.contains("! autocon5")),
        "{}",
        rows.join("\n")
    );
}

#[test]
fn a_failed_deploy_is_red_on_its_title_and_its_nobs_line_and_marks_its_chapter() {
    let buffer = render(refused(), 100, 30);

    let (x, y) = position(
        &buffer,
        " run  lab deploy --sudo-no-prompt -s ch1",
        "exit 1",
    );
    assert_eq!(buffer[(x, y)].fg, bad());
    assert!(row_has_no_green(&buffer, y));
    let (x, y) = position(&buffer, "nobs: lab deploy: node containers", "nobs:");
    assert_eq!(buffer[(x, y)].fg, bad());
    assert!(lines(&buffer).iter().any(|line| line.contains("! ch1")));
}

#[test]
fn the_question_and_the_run_pane_show_each_lab_command_with_the_sudo_flag() {
    for (key, word, clause) in [
        (
            'D',
            "deploy",
            "Deploy chapter ch1, which takes the other chapters' services down?",
        ),
        (
            'X',
            "destroy",
            "Destroy chapter ch1, which removes the chapter's volumes, every node and the other chapters' services?",
        ),
    ] {
        let command =
            format!("nobs --environment {LAB_DIR} lab {word} --yes --sudo-no-prompt -s ch1");
        let folder = PathBuf::from(LAB_DIR);
        let folder = folder.file_name().unwrap().to_string_lossy();
        let shown = format!("nobs --environment {folder} lab {word} --yes --sudo-no-prompt -s ch1");
        let asking = || {
            let mut model = lab_model();
            press(&mut model, KeyCode::Char(key));
            model
        };
        let mut running = asking();
        press(&mut running, KeyCode::Char('y'));

        let asked = lines(&render(asking(), 100, 30));
        let question = question_rows(&asked).join(" ");
        let pane = lines(&render(running, 100, 30)).join("\n");

        assert!(
            question.contains(&format!("{clause} y/n {shown}")),
            "{question}"
        );
        assert!(!question.contains(LAB_DIR), "{question}");
        assert!(pane.contains(&format!("$ {command}")), "{pane}");
    }
}

fn maintenance_model(logs_failed: bool) -> Shell {
    let source =
        Fixed::from_lab_vars(&lab_vars::read(&fs::read_to_string(ENV_ONE).unwrap()).unwrap());
    let devices = source.devices().unwrap();
    let dir = PathBuf::from(ENV_DIR);
    let mut lab = locate(&dir, Some(&dir)).unwrap();
    lab.dir = PathBuf::from("/home/me/ws/autocon5");
    let mut model = model_with(false, logs_failed, Some(Arc::new(source)), Some(lab));
    press(&mut model, KeyCode::Char('1'));
    model.apply(Update::Devices(Ok(devices)));
    model
}

fn maintained(logs_failed: bool) -> Shell {
    let mut model = maintenance_model(logs_failed);
    press(&mut model, KeyCode::Char('m'));
    press(&mut model, KeyCode::Char('y'));
    model
}

#[test]
fn a_failed_maintenance_marks_its_device_row() {
    let mut model = maintained(false);
    model.apply(Update::ActionEnded(End::Exited(1)));

    let screen = lines(&render(model, 100, 30));

    assert!(
        screen.iter().any(|line| line.starts_with("│!  srl1")),
        "{}",
        screen.join("\n")
    );
}

#[test]
fn nodes_show_question_marks_until_a_good_answer_whatever_the_error_row_does() {
    let left_of = |screen: &[String], name: &str| {
        let line = screen.iter().find(|line| line.contains(name)).unwrap();
        line.split("││").next().unwrap().to_string()
    };
    let unknown = |screen: &[String]| {
        let text = screen.join("\n");
        assert!(text.contains("│ Nodes   ?"), "{text}");
        for name in ["nobs-t-srl1", "nobs-t-srl2"] {
            let row = left_of(screen, name);
            assert!(row.contains('?') && !row.contains("running"), "{row}");
        }
    };
    let waiting = lines(&render(unpolled_lab_model(LAB_DIR), 100, 30)).join("\n");
    assert!(waiting.contains("│ Nodes   ?"), "{waiting}");

    let mut model = lab_model();
    model.apply(Update::Nodes(Err("docker is gone".to_string())));
    press(&mut model, KeyCode::Char('x'));
    let failed = lines(&render(model, 100, 30));
    unknown(&failed);
    assert!(!failed.join("\n").contains("docker is gone"));

    let mut model = lab_model();
    model.apply(Update::Nodes(Err("docker is gone".to_string())));
    model.apply(Update::Services(
        1,
        defined(&CH2),
        Err("exit 1".to_string()),
    ));
    unknown(&lines(&render(model, 100, 30)));

    let mut model = lab_model();
    model.apply(Update::Stopped("nodes".to_string()));
    press(&mut model, KeyCode::Char('x'));
    unknown(&lines(&render(model, 100, 30)));

    let mut model = lab_model();
    model.apply(Update::Nodes(Err("docker is gone".to_string())));
    model.apply(Update::Nodes(Ok(vec![node(
        "nobs-t-srl1",
        Some("running"),
    )])));
    let answered = lines(&render(model, 100, 30));
    assert!(left_of(&answered, "nobs-t-srl1").contains("running"));
    assert!(answered.join("\n").contains("│ Nodes   1 of 1 running"));
}

#[test]
fn a_node_name_longer_than_the_pane_keeps_the_state_mark_and_no_other_column() {
    let long = "nobs-t-a-node-name-longer-than-any-pane-of-the-lab-workbench";
    for (width, height) in SIZES {
        let mut model = lab_model();
        model.apply(Update::Nodes(Ok(vec![node(long, Some("running"))])));

        let screen = lines(&render(model, width, height));

        let top = screen
            .iter()
            .position(|line| line.contains("╭ nodes"))
            .unwrap();
        let pane = |row: usize| screen[row].split("││").next().unwrap().to_string();
        assert!(!pane(top + 1).contains("KIND"), "{}", screen.join("\n"));
        let row = pane(top + 2);
        assert!(row.ends_with("… ●"), "{}", screen.join("\n"));
    }
}

#[test]
fn a_long_refusal_wraps_whole_into_the_run_pane_and_is_red_on_every_row() {
    golden("run-refused", refused);

    let buffer = render(refused(), 100, 30);

    for needle in [
        "nobs: lab deploy: node containers",
        "run nobs lab destroy first",
    ] {
        let (x, y) = position(&buffer, needle, needle);
        let start = (0..x)
            .rev()
            .find(|x| buffer[(*x, y)].symbol() == "│")
            .unwrap()
            + 1;
        assert!(
            (start..x + 5).all(|x| buffer[(x, y)].fg == bad()),
            "{needle}"
        );
    }
}

fn not_run() -> Shell {
    let mut model = lab_model();
    press(&mut model, KeyCode::Char('X'));
    press(&mut model, KeyCode::Char('y'));
    model.apply(Update::ActionError(
        "sudo: a password is required".to_string(),
    ));
    model.apply(Update::ActionError(sudo_refused_line("lab destroy")));
    later(&mut model, 2);
    model.apply(Update::ActionEnded(End::Exited(1)));
    model.apply(Update::Asked(Ok(false)));
    model
}

#[test]
fn a_sudo_without_a_password_shows_not_run_in_yellow_with_no_time() {
    golden("run-not-run", not_run);

    let buffer = render(not_run(), 100, 30);

    let (x, y) = position(
        &buffer,
        " run  lab destroy --sudo-no-prompt -s ch1",
        "not run",
    );
    assert_eq!(buffer[(x, y)].fg, warning());
    let (x, y) = position(&buffer, "│ Last run", "not run");
    assert_eq!(buffer[(x, y)].bg, warning());
}

#[test]
fn a_short_run_pane_drops_the_command_line_to_keep_the_whole_refusal() {
    pinned(refused_in(LONG_LAB_DIR), "run-refused-long", 60, 15);
}

#[test]
fn under_an_error_row_the_run_pane_gives_way_to_the_lab_minimum_and_keeps_the_newest_rows() {
    let mut model = refused_in(LONG_LAB_DIR);
    model.apply(Update::Services(
        1,
        defined(&CH2),
        Err("exit 1".to_string()),
    ));

    pinned(model, "run-refused-error", 60, 15);
}

fn long_refusal() -> String {
    let names: Vec<String> = (1..=10)
        .map(|node| format!("clab-nobs-t-book-nobs-t-srl{node}"))
        .collect();
    format!(
        "nobs: lab deploy: node containers already exist ({}); run nobs lab destroy first",
        names.join(", ")
    )
}

fn with_long_refusal(mut model: Shell) -> Shell {
    model.apply(Update::ActionLine(long_refusal()));
    model.apply(Update::ActionEnded(End::Exited(1)));
    model
}

fn chapter_two_refused() -> Shell {
    let mut model = lab_model();
    press(&mut model, KeyCode::Char('j'));
    press(&mut model, KeyCode::Char('D'));
    press(&mut model, KeyCode::Char('y'));
    let mut model = with_long_refusal(model);
    model.apply(Update::Services(
        1,
        defined(&CH2),
        Err("exit 1".to_string()),
    ));
    model
}

fn second_stack_refused() -> Shell {
    let mut model = model(false, true);
    press(&mut model, KeyCode::Char('j'));
    press(&mut model, KeyCode::Char('u'));
    press(&mut model, KeyCode::Char('y'));
    with_long_refusal(model)
}

fn pane_rows(model: Shell, width: u16, height: u16) -> usize {
    let screen = lines(&render(model, width, height));
    let top = screen
        .iter()
        .position(|line| line.starts_with("╭ run"))
        .unwrap();
    screen.len() - 1 - top
}

#[test]
fn the_run_pane_stops_at_the_lab_minimum_and_the_chapters_scroll_to_the_selected_one() {
    pinned(chapter_two_refused(), "run-least-lab", 60, 15);
}

#[test]
fn the_run_pane_grows_past_half_only_up_to_each_workbench_minimum() {
    let heights = vec![
        ("lab", pane_rows(chapter_two_refused(), 60, 15)),
        ("services", pane_rows(second_stack_refused(), 60, 15)),
        (
            "devices",
            pane_rows(with_long_refusal(maintained(true)), 60, 20),
        ),
    ];

    assert_eq!(heights, [("lab", 4), ("services", 6), ("devices", 9)]);
}

#[test]
fn a_long_question_wraps_whole_inside_its_box() {
    golden("question-long", long_question);
}

#[test]
fn a_long_command_wraps_whole_onto_the_first_rows_of_the_run_pane() {
    golden("run-long", || {
        let mut model = long_question();
        press(&mut model, KeyCode::Char('y'));
        model.apply(Update::ActionLine(
            " Container nobs-t-packt-sonda-1  Starting".to_string(),
        ));
        model
    });
}

#[test]
fn the_question_frame_is_pinned() {
    let mut model = model(false, false);
    press(&mut model, KeyCode::Char('j'));
    press(&mut model, KeyCode::Char('X'));

    pinned(model, "question", 100, 30);
}

#[test]
fn a_question_over_an_open_run_pane_frame_is_pinned() {
    let mut model = ran(None, false);
    press(&mut model, KeyCode::Char('q'));

    pinned(model, "question-run-pane", 60, 15);
}

fn services_model() -> Shell {
    model(false, false)
}

#[test]
fn a_narrow_key_line_ends_in_a_whole_hint() {
    for build in [services_model as fn() -> Shell, lab_model] {
        let wide = lines(&render(build(), 200, 30)).pop().unwrap();
        let narrow = lines(&render(build(), 60, 15)).pop().unwrap();

        assert!(!narrow.contains('…'), "{narrow}");
        let mut wide_hints = wide.trim().split("  ");
        assert!(
            narrow
                .trim()
                .split("  ")
                .all(|hint| wide_hints.any(|whole| whole == hint)),
            "{narrow}\n{wide}"
        );
        assert!(narrow.trim_end().ends_with("? help"), "{narrow}");
    }
}

fn asked(action: &Action) -> Shell {
    if action.ask == Ask::Push {
        return push_asked();
    }
    let mut model = match action.row {
        Row::Stack | Row::Service => services_model(),
        Row::Device | Row::Node | Row::EveryNode => maintenance_model(false),
        Row::Interface => on_lab_interfaces(),
        Row::Chapter | Row::Lab([Nodes::Chapters, ..]) => lab_model(),
        Row::Lab([Nodes::Project, ..]) => project_bench(),
        Row::Lab(_) => topology_bench(),
    };
    press(&mut model, KeyCode::Char(action.key));
    model
}

#[test]
fn the_longest_question_of_the_table_shows_whole_at_60_by_15() {
    let length = |model: &Shell| model.question().map_or(0, |question| question.text().len());
    let longest = ACTIONS.iter().map(asked).max_by_key(length).unwrap();
    let question = longest.question().unwrap();
    let text = format!("{} {}", question.text(), question.command().unwrap());

    let screen = lines(&render(longest, 60, 15));

    let shown = question_rows(&screen);
    let squeezed = |text: &str| text.split_whitespace().collect::<String>();
    assert!(text.contains("? y/n"), "{text}");
    assert_eq!(
        squeezed(&shown.concat()),
        squeezed(&text),
        "{}",
        screen.join("\n")
    );
    assert!(shown.iter().any(|line| line.ends_with("y/n")));
}

#[test]
fn a_help_that_does_not_fit_says_j_k_more_and_a_help_that_fits_does_not() {
    let mut opened = pressed('?');
    press(&mut opened, KeyCode::Char('?'));
    let opened = lines(&render(opened, 60, 15)).join("\n");
    let mut lab = lab_model();
    press(&mut lab, KeyCode::Char('?'));
    press(&mut lab, KeyCode::Char('?'));
    let fitting = lines(&render(lab, 100, 30)).join("\n");

    assert!(opened.contains("j/k more"), "{opened}");
    assert!(!fitting.contains("j/k more"), "{fitting}");
}

#[test]
fn three_and_the_lab_switcher_entry_exist_only_in_a_book_lab() {
    let environment = pressed('3');
    let book = || {
        let mut model = lab_model();
        model.apply(Update::Devices(Ok(Fixed::from_lab_vars(
            &lab_vars::read(&fs::read_to_string(ENV_ONE).unwrap()).unwrap(),
        )
        .devices()
        .unwrap())));
        press(&mut model, KeyCode::Char('1'));
        model
    };

    assert_eq!(environment.workbench(), Workbench::Observability);
    let screen = lines(&render(environment, 100, 30));
    assert!(!screen[0].contains("3 lab"), "{}", screen[0]);
    assert!(
        screen[0].contains("   1 devices   2 services   3 obs "),
        "{}",
        screen[0]
    );
    let screen = lines(&render(book(), 100, 30));
    assert!(screen[0].contains("3 lab"), "{}", screen[0]);
    assert!(
        screen[29].starts_with(" Tab next tab  Enter open  j/k move"),
        "{}",
        screen[29]
    );
    assert!(!screen[29].contains("m maintenance"), "{}", screen[29]);
}

fn summarised() -> Vec<Alert> {
    let mut list = alerts();
    list[0].annotations.insert(
        "summary".to_string(),
        "peer 10.1.99.2 is active, expected established".to_string(),
    );
    list
}

fn observed(mut model: Shell, update: Update, key: char) -> Shell {
    model.apply(update);
    press(&mut model, KeyCode::Char(key));
    model
}

fn observability() -> Shell {
    observed(devices_model(), Update::Alerts(Ok(summarised())), '3')
}

fn observability_none() -> Shell {
    after(project_lab(), &[KeyCode::Char('3')])
}

fn project_lab() -> Shell {
    devices_model_in(
        PROJECT_LAB,
        "expected/lab_vars.yml",
        "/home/me/nobs-t-project",
    )
}

fn observability_down() -> Shell {
    after(environment_down(), &[KeyCode::Char('3')])
}

fn observability_unknown() -> Shell {
    after(environment_unpolled(), &[KeyCode::Char('3')])
}

fn observability_no_answer() -> Shell {
    observed(
        devices_model(),
        Update::Alerts(Err("refused".to_string())),
        '3',
    )
}

fn observability_book() -> Shell {
    observability_book_named("BgpSessionNotUp")
}

fn observability_book_named(alertname: &str) -> Shell {
    let mut model = lab_devices_model();
    model.apply(listing(
        0,
        ps(&[("alertmanager", "running", 9093, "40 seconds ago")]),
    ));
    let mut list = summarised();
    for alert in &mut list {
        alert
            .labels
            .insert("device".to_string(), "nobs-t-srl1".to_string());
        alert
            .labels
            .insert("alertname".to_string(), alertname.to_string());
    }
    observed(model, Update::Alerts(Ok(list)), '4')
}

fn observability_empty() -> Shell {
    observed(devices_model(), Update::Alerts(Ok(Vec::new())), '3')
}

fn lab_lines() -> Vec<(BTreeMap<String, String>, LokiLine)> {
    [
        (2, "srl2", "interface ethernet-1/1: oper-state up"),
        (4, "srl9", "BGP neighbor 10.1.99.9: state active"),
        (6, "srl1", "BGP neighbor 10.1.99.2: connect retry"),
        (9, "srl2", "interface ethernet-1/1: oper-state down"),
        (17, "srl1", "BGP neighbor 10.1.99.2: state active"),
        (22, "srl1", "system: ntp server 10.0.0.1 is reachable"),
    ]
    .into_iter()
    .map(|(before, device, text)| (labels(&[("device", device)]), loki_line(before, 0, text)))
    .collect()
}

fn observability_logs() -> Shell {
    let mut model = observability();
    model.apply(Update::LabLogs(Ok(lab_lines())));
    after(model, &[KeyCode::Char(']')])
}

fn logs_no_answer() -> Shell {
    let mut model = observability_logs();
    model.apply(Update::LabLogs(Err("refused".to_string())));
    model
}

fn logs_unknown() -> Shell {
    after(
        environment_unpolled(),
        &[KeyCode::Char('3'), KeyCode::Char(']')],
    )
}

fn logs_down() -> Shell {
    after(
        environment_down(),
        &[KeyCode::Char('3'), KeyCode::Char(']')],
    )
}

fn logs_none() -> Shell {
    after(observability_none(), &[KeyCode::Char(']')])
}

fn paused(model: Shell) -> Shell {
    after(model, &[KeyCode::Char('f')])
}

fn logs_answering(mut model: Shell) -> Shell {
    model.apply(listing(0, ps(&ENVIRONMENT[2..3])));
    model.apply(Update::LabLogs(Ok(lab_lines())));
    after(model, &[KeyCode::Char('3'), KeyCode::Char(']')])
}

fn unpolled_again(mut model: Shell) -> Shell {
    model.apply(Update::Services(
        0,
        Err("refused".to_string()),
        Err("refused".to_string()),
    ));
    after(model, &[KeyCode::Char('x'), KeyCode::Char('x')])
}

fn without_logs(mut model: Shell) -> Shell {
    model.apply(Update::Services(0, defined(&[]), Ok(Vec::new())));
    model
}

fn still_paused(model: Shell) -> Shell {
    assert!(!model.lab_logs().1);
    model
}

#[test]
fn the_logs_view_frames_are_pinned() {
    golden("observability-logs", observability_logs);
    golden("observability-logs-paused", || {
        after(paused(observability_logs()), &[KeyCode::Char('j')])
    });
    golden("observability-logs-no-answer", logs_no_answer);
    golden("observability-logs-unknown", logs_unknown);
    golden("observability-logs-down", logs_down);
    golden("observability-logs-none", logs_none);
    golden("observability-logs-paused-no-answer", || {
        paused(logs_no_answer())
    });
    golden("observability-logs-paused-unknown", || {
        still_paused(unpolled_again(paused(logs_answering(
            environment_unpolled(),
        ))))
    });
    golden("observability-logs-paused-down", || {
        still_paused(stack_down(paused(logs_answering(environment_unpolled()))))
    });
    golden("observability-logs-paused-none", || {
        still_paused(without_logs(paused(logs_answering(project_lab()))))
    });
}

fn device_logs_answering() -> Shell {
    let mut model = project_lab();
    model.apply(listing(0, ps(&ENVIRONMENT[2..3])));
    let device = model.selected_device().unwrap().name.clone();
    model.apply(Update::DeviceLogs(device, Ok(device_logs())));
    press(&mut model, KeyCode::Enter);
    while model.tab() != Tab::Logs {
        press(&mut model, KeyCode::Char(']'));
    }
    model
}

fn simulator_logs() -> Shell {
    let mut model = after(simulator_model(), &[KeyCode::Char(']')]);
    let lines = LOG_LINES.iter().map(|line| format!("13:42:02 {line}"));
    model.apply(Update::Logs(
        0,
        "sonda-server".to_string(),
        Ok(lines.collect()),
    ));
    model
}

fn simulator_logs_and_shell() -> Shell {
    let mut model = simulator_logs();
    opened(&mut model);
    leave(&mut model);
    while model.tab() != Tab::Logs {
        press(&mut model, KeyCode::Char(']'));
    }
    model
}

#[test]
fn a_logs_view_says_its_state_at_the_smallest_size() {
    type View = (&'static str, fn() -> Shell, &'static str);
    type Change = (Reach, fn(Shell) -> Shell);
    let views: [View; 4] = [
        ("observability", || logs_answering(project_lab()), " │"),
        ("device", device_logs_answering, "│"),
        ("service with a Scenarios tab", simulator_logs, "│"),
        ("service with four tabs", simulator_logs_and_shell, "│"),
    ];
    let changes: [Change; 5] = [
        (Reach::Answers, |model| model),
        (Reach::NoAnswer, |mut model| {
            model.apply(Update::LabLogs(Err("refused".to_string())));
            model
        }),
        (Reach::Unknown, unpolled_again),
        (Reach::StackDown, stack_down),
        (Reach::NotInLab, |mut model| {
            let simulator = [("sonda-server", "running", 8085, "36 seconds ago")];
            model.apply(listing(0, ps(&simulator)));
            model
        }),
    ];
    let mut failures = Vec::new();
    for (view, build, edge) in views {
        for (reach, change) in changes {
            for word in ["following", "paused"] {
                let set = if word == "paused" {
                    paused(build())
                } else {
                    build()
                };
                let model = change(set);
                assert_eq!(model.reach(status::Service::Logs), reach, "{view} {word}");
                assert_eq!(model.tab(), Tab::Logs, "{view} {reach:?} {word}");

                let rows = lines(&render(model, 60, 15));

                let title = rows.iter().position(|row| row.starts_with('╭')).unwrap();
                if !rows[title + 1].ends_with(&format!(" {word}{edge}")) {
                    failures.push(format!("{view} {reach:?} {word}\n{}", rows.join("\n")));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

fn logs_screen(held: Vec<(BTreeMap<String, String>, LokiLine)>) -> Vec<String> {
    let mut model = observability();
    model.apply(Update::LabLogs(Ok(held)));
    lines(&render(after(model, &[KeyCode::Char(']')]), 100, 30))
}

#[test]
fn the_newest_line_is_at_the_top_with_its_device_in_front() {
    let mut oldest_first = lab_lines();
    oldest_first.reverse();

    let screen = logs_screen(oldest_first);

    assert!(
        screen[8].starts_with("│  13:42:05  srl2  interface ethernet-1/1: oper-state up "),
        "{}",
        screen[8]
    );
    assert!(
        screen[13].starts_with("│  13:41:45  srl1  system: ntp server"),
        "{}",
        screen[13]
    );
}

fn logs_top(filter: Option<&str>) -> Vec<String> {
    let mut model = observability_logs();
    if let Some(text) = filter {
        model = with_filter(model, text);
    }
    lines(&render(model, 100, 30))[6..8].to_vec()
}

fn logs_header(filter: Option<&str>) -> String {
    logs_top(filter)[1].clone()
}

fn with_filter(model: Shell, text: &str) -> Shell {
    let mut keys = vec![KeyCode::Char('/')];
    keys.extend(text.chars().map(KeyCode::Char));
    keys.push(KeyCode::Enter);
    after(model, &keys)
}

#[test]
fn a_kept_filter_that_keeps_every_line_says_how_many_of_how_many() {
    let top = logs_top(Some("e"));

    assert!(top[0].ends_with("─ /e 6 of 6 ╮"), "{top:#?}");
    assert!(top[1].starts_with("│ all devices  "), "{top:#?}");
    assert!(!top[1].contains("line"), "{top:#?}");
}

#[test]
fn with_no_filter_kept_the_header_says_how_many_lines() {
    let header = logs_header(None);

    assert!(header.starts_with("│ all devices   6 lines "), "{header}");
}

const MARK_SIZES: [(u16, u16); 4] = [(60, 15), (80, 24), (100, 30), (150, 40)];

struct MarkedView {
    name: &'static str,
    build: fn() -> Shell,
    window_keys: &'static str,
    filter: &'static str,
    mark: &'static str,
}

fn marked_views() -> Vec<MarkedView> {
    let view = |name, build, window_keys, filter, mark| MarkedView {
        name,
        build,
        window_keys,
        filter,
        mark,
    };
    vec![
        view("devices", devices_model, "", "srl1", "/srl1 1 of 2"),
        view("overview", || on_tab(0), "-", "", "last 15m"),
        view("timeline", || on_tab(2), "-", "", "last 15m"),
        view(
            "device logs",
            || on_tab(3),
            "[-]",
            "BGP",
            "/BGP 4 of 5  last 15m",
        ),
        view("config", config_shown, "", "entry 1", "/entry 1 11 of 41"),
        view(
            "intended config",
            intended_differs,
            "",
            "address",
            "/address 1 of 6",
        ),
        view(
            "service logs",
            || logs_model(false),
            "",
            "ring",
            "/ring 2 of 4",
        ),
        view("alerts", observability, "-", "firing", "/firing 1 of 2"),
        view(
            "metrics",
            observability_metrics,
            "-",
            "srl1",
            "/srl1 1 of 4  last 15m",
        ),
        view(
            "lab logs",
            observability_logs,
            "-",
            "BGP",
            "/BGP 3 of 6  last 15m",
        ),
    ]
}

fn with_keys(model: Shell, keys: &str) -> Shell {
    let keys: Vec<KeyCode> = keys.chars().map(KeyCode::Char).collect();
    after(model, &keys)
}

#[test]
fn a_kept_filter_and_a_changed_window_stand_in_the_top_border_of_their_box() {
    let mut failures = Vec::new();
    for view in marked_views() {
        for (width, height) in MARK_SIZES {
            let mut model = with_keys((view.build)(), view.window_keys);
            if !view.filter.is_empty() {
                model = with_filter(model, view.filter);
            }
            let mark = if view.name == "devices" && width < 100 {
                "/srl1"
            } else {
                view.mark
            };

            let screen = lines(&render(model, width, height)).join("\n");

            if !screen.contains(&format!("─ {mark} ╮")) {
                failures.push(format!("{} {width}x{height}\n{screen}", view.name));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn with_no_filter_and_the_default_window_no_top_border_has_a_mark() {
    let mut failures = Vec::new();
    for view in marked_views() {
        for (width, height) in MARK_SIZES {
            let screen = lines(&render((view.build)(), width, height)).join("\n");

            assert!(screen.contains("─╮"), "{screen}");
            if screen.contains(" ╮") {
                failures.push(format!("{} {width}x{height}\n{screen}", view.name));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn a_changed_window_leaves_no_mark_on_the_alerts_box() {
    for (width, height) in MARK_SIZES {
        let model = with_keys(observability(), "-");
        assert_eq!((model.tab(), model.window()), (Tab::Alerts, 15));

        let screen = lines(&render(model, width, height)).join("\n");

        assert!(!screen.contains(" ╮"), "{screen}");
    }
}

#[test]
fn a_kept_filter_has_no_count_while_its_view_draws_no_rows() {
    type Case = (
        &'static str,
        fn() -> Shell,
        &'static str,
        &'static str,
        fn(Shell) -> Shell,
    );
    let no_devices: fn(Shell) -> Shell = |mut model| {
        model.apply(Update::Devices(Ok(Vec::new())));
        assert!(model.source_note().is_some());
        model
    };
    let cases: [Case; 5] = [
        (
            "device logs",
            || on_tab(3),
            "BGP",
            "BGP neighbor",
            |mut model| {
                let refused = Err("refused".to_string());
                model.apply(Update::DeviceLogs("srl1".to_string(), refused));
                model
            },
        ),
        (
            "device logs, no devices",
            || on_tab(3),
            "BGP",
            "BGP neighbor",
            no_devices,
        ),
        (
            "lab logs",
            observability_logs,
            "BGP",
            "BGP neighbor",
            |mut model| {
                model.apply(Update::LabLogs(Err("refused".to_string())));
                model
            },
        ),
        (
            "metrics",
            observability_metrics,
            "srl1",
            "INTERFACES UP",
            stack_down,
        ),
        (
            "config",
            config_shown,
            "entry 1",
            "ipv4 entry 1",
            no_devices,
        ),
    ];
    let mut failures = Vec::new();
    for (name, build, filter, row, change) in cases {
        let drawn = |model| lines(&render(model, 100, 30)).join("\n");
        let filtered = || with_filter(build(), filter);
        let before = drawn(filtered());
        assert!(before.contains(row), "{name}\n{before}");
        assert!(
            before.contains(&format!("─ /{filter} ")),
            "{name}\n{before}"
        );
        assert!(
            !before.contains(&format!("─ /{filter} ╮")),
            "{name}\n{before}"
        );

        let after = drawn(change(filtered()));

        assert!(!after.contains(row), "{name}\n{after}");
        if !after.contains(&format!("─ /{filter} ╮")) {
            failures.push(format!("{name}\n{after}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

fn marked_border(name: &str, filter: &str, width: u16, height: u16) -> String {
    let mut model = devices_model();
    let mut devices = model.devices().to_vec();
    devices[0].name = name.to_string();
    model.apply(Update::Devices(Ok(devices)));
    model.apply(Update::DeviceLogs(name.to_string(), Ok(device_logs())));
    let model = with_filter(with_keys(after(model, &[KeyCode::Enter]), "]]-]"), filter);
    assert_eq!(model.tab(), Tab::Logs);
    lines(&render(model, width, height))[2].clone()
}

#[test]
fn a_mark_with_little_room_loses_its_count_then_the_end_of_its_filter() {
    let whole = marked_border("srl1", "BGP", 60, 15);
    let uncounted = marked_border("srl1", "neighbor 10.1", 60, 15);
    let cut = marked_border("srl1", "neighbor 10.1.99.2", 60, 15);
    let wide_letters = marked_border("srl1", "界界界界界界界界界", 60, 15);

    assert!(
        whole.ends_with("╭ srl1 ────── /BGP 4 of 5  last 15m ╮"),
        "{whole}"
    );
    assert!(
        uncounted.ends_with("╭ srl1 ─── /neighbor 10.1  last 15m ╮"),
        "{uncounted}"
    );
    assert!(
        cut.ends_with("╭ srl1 ─ /neighbor 10.1.…  last 15m ╮"),
        "{cut}"
    );
    assert!(wide_letters.contains("…  last 15m ╮"), "{wide_letters}");
}

#[test]
fn a_long_filter_beside_a_long_name_keeps_the_window_whole() {
    let name = "nobs-t-a-device-whose-name-is-longer-than-every-box-of-the-screen-at-150-columns-and-then-some-more";
    for (width, height) in MARK_SIZES {
        let border = marked_border(name, &"neighbor ".repeat(20), width, height);

        assert!(border.contains("╭ nobs-t-a-device-"), "{border}");
        assert!(border.contains("─ /"), "{border}");
        assert!(border.ends_with("…  last 15m ╮"), "{border}");
    }
}

#[test]
fn a_traffic_title_that_does_not_fit_its_column_loses_a_word_before_it_is_cut() {
    let title = |width, height| {
        let model = with_keys(observability_metrics(), "-");
        lines(&render(model, width, height)).join("\n")
    };

    let narrow = title(60, 15);
    let wide = title(100, 30);

    assert!(
        narrow.contains("BGP SESSIONS UP TRAFFIC IN 15m "),
        "{narrow}"
    );
    assert!(wide.contains("TRAFFIC IN, LAST 15m "), "{wide}");
}

#[test]
fn a_line_without_a_device_does_not_show() {
    let mut held = lab_lines();
    held.push((
        labels(&[("job", "lab")]),
        loki_line(1, 0, "a line with no device"),
    ));

    let screen = logs_screen(held).join("\n");

    assert!(!screen.contains("a line with no device"), "{screen}");
    assert!(screen.contains("│ all devices   6 lines "), "{screen}");
}

#[test]
fn a_line_of_another_device_shows_with_its_name() {
    let screen = logs_screen(lab_lines()).join("\n");

    assert!(
        screen.contains("│  13:42:03  srl9  BGP neighbor 10.1.99.9: state active "),
        "{screen}"
    );
}

#[test]
fn the_alerts_table_keeps_one_space_before_the_border() {
    for name in [
        "BgpSessionNotUp",
        "BgpSessionNotUpForAVeryLongTimeOnThisPeer",
    ] {
        for width in 60..=100 {
            let screen = lines(&render(observability_book_named(name), width, 15));
            let rows: Vec<&String> = screen
                .iter()
                .filter(|line| line.contains("NAME") || line.contains("10.1.2.2"))
                .collect();
            assert_eq!(rows.len(), 2, "{width}\n{}", screen.join("\n"));
            for row in rows {
                let cells: Vec<char> = row.chars().collect();
                assert_eq!(cells[cells.len() - 3], ' ', "{width}\n{row}");
            }
        }
    }
}

fn cell_x(buffer: &Buffer, y: u16, needle: &str) -> Option<u16> {
    let signs: Vec<String> = needle.chars().map(String::from).collect();
    (0..buffer.area.width).find(|&x| {
        signs.iter().enumerate().all(|(offset, sign)| {
            let at = x + u16::try_from(offset).unwrap();
            at < buffer.area.width && buffer[(at, y)].symbol() == sign
        })
    })
}

fn style_of(buffer: &Buffer, needle: &str) -> ratatui::style::Style {
    let screen = lines(buffer).join("\n");
    let (x, y) = (0..buffer.area.height)
        .find_map(|y| cell_x(buffer, y, needle).map(|x| (x, y)))
        .unwrap_or_else(|| panic!("{needle} not in\n{screen}"));
    buffer[(x, y)].style()
}

#[test]
fn the_focused_box_has_a_bold_accent_border_and_the_others_a_plain_border_colour() {
    for depth in [Depth::TrueColor, Depth::Ansi256] {
        let theme = Theme::new(depth);
        let check = |model: Shell, focused: &str, others: &[&str]| {
            let mut model = model;
            model.set_theme(theme);
            let buffer = render(model, 100, 30);
            let on = style_of(&buffer, &format!("╭ {focused}"));
            assert_eq!(on.fg, theme.accent().fg, "{depth:?} {focused}");
            assert!(
                on.add_modifier.contains(Modifier::BOLD),
                "{depth:?} {focused}"
            );
            for other in others {
                let off = style_of(&buffer, &format!("╭ {other}"));
                assert_eq!(off.fg, theme.border().fg, "{depth:?} {other}");
                assert_ne!(off.fg, on.fg, "{depth:?} {other}");
                assert!(
                    !off.add_modifier.contains(Modifier::BOLD),
                    "{depth:?} {other}"
                );
            }
        };
        check(devices_model(), "devices 2", &["srl1"]);
        let mut detail = devices_model();
        press(&mut detail, KeyCode::Enter);
        check(detail, "srl1", &["devices 2"]);
        let mut menu = devices_model();
        press(&mut menu, KeyCode::Char('a'));
        check(menu, "actions", &["devices 2", "srl1"]);
    }
}

#[test]
fn a_silenced_alert_row_has_the_dim_colour_without_the_dim_modifier() {
    for depth in [Depth::TrueColor, Depth::Ansi256] {
        let theme = Theme::new(depth);
        let mut model = devices_model();
        model.set_theme(theme);
        let buffer = render(model, 100, 30);

        let silenced = style_of(&buffer, "silenced");

        assert!(theme.dim().fg.is_some(), "{depth:?}");
        assert_eq!(silenced.fg, theme.dim().fg, "{depth:?}");
        assert!(!silenced.add_modifier.contains(Modifier::DIM), "{depth:?}");
    }
}

fn alerts_with(theme: Theme) -> Buffer {
    let mut model = observability();
    model.set_theme(theme);
    render(model, 100, 30)
}

fn shows(buffer: &Buffer, sign: &str) -> bool {
    lines(buffer).iter().any(|row| row.contains(sign))
}

#[test]
fn a_firing_alert_carries_its_emoji_only_while_emoji_are_on() {
    assert!(shows(&alerts_with(theme().with_emoji(true)), "🔥"));
    assert!(!shows(&alerts_with(theme().with_emoji(false)), "🔥"));
    assert!(!shows(&alerts_with(theme()), "🔥"));
}

#[test]
fn a_row_with_an_emoji_keeps_the_alert_table_aligned() {
    let buffer = alerts_with(theme().with_emoji(true));
    let rows: Vec<u16> = (0..buffer.area.height)
        .filter(|&y| cell_x(&buffer, y, "BgpSessionNotUp").is_some())
        .filter(|&y| cell_x(&buffer, y, "warning").is_some())
        .collect();
    assert_eq!(rows.len(), 2, "{}", lines(&buffer).join("\n"));
    let fire = cell_x(&buffer, rows[0], "🔥").unwrap();
    let name = cell_x(&buffer, rows[0], "BgpSessionNotUp").unwrap();
    assert_eq!(name, fire + 3);
    let column = |needle: &str| [rows[0], rows[1]].map(|y| cell_x(&buffer, y, needle).unwrap());
    let devices = column("srl1");
    assert_eq!(devices[0], devices[1]);
    let severities = column("warning");
    assert_eq!(severities[0], severities[1]);
}

#[test]
fn a_maintenance_emoji_keeps_a_space_before_the_device_name() {
    let mut model = devices_model();
    model.set_theme(theme().with_emoji(true));
    let buffer = render(model, 100, 30);
    let screen = lines(&buffer).join("\n");
    let y = (0..buffer.area.height)
        .find(|&y| cell_x(&buffer, y, "🔧").is_some())
        .unwrap_or_else(|| panic!("{screen}"));
    let mark = cell_x(&buffer, y, "🔧").unwrap();
    assert_eq!(cell_x(&buffer, y, "srl2"), Some(mark + 3), "{screen}");
}

#[test]
fn the_ascii_theme_has_no_emoji() {
    let buffer = alerts_with(theme().with_emoji(true).with_ascii(true));
    let screen = lines(&buffer).join("\n");
    assert!(screen.chars().all(|sign| sign < '\u{1F000}'), "{screen}");
    assert!(shows(&buffer, "firing"), "{screen}");
}

#[test]
fn the_observability_frames_are_pinned() {
    golden("observability", observability);
    golden("observability-none", observability_none);
    pinned(observability_down(), "observability-down", 60, 15);
    pinned(observability_unknown(), "observability-unknown", 60, 15);
    pinned(observability_no_answer(), "observability-no-answer", 60, 15);
    pinned(observability_book(), "observability-book", 60, 15);
    pinned(observability_empty(), "observability-empty", 60, 15);
    pinned(
        after(observability(), &[KeyCode::Char('?')]),
        "help-observability",
        60,
        15,
    );
}

#[test]
fn the_alerts_table_has_a_bold_dim_header_chips_and_a_full_width_selected_bar() {
    let buffer = render(observability(), 100, 30);

    let header = position(&buffer, "│  NAME", "NAME");
    assert!(buffer[header].modifier.contains(Modifier::BOLD));
    assert!(buffer[header].modifier.contains(dim()));
    for (anchor, word, role) in [
        ("srl1", "warning", Role::Warning),
        ("warning", "firing", Role::Bad),
        ("warning", "silenced", Role::Dim),
    ] {
        let at = position(&buffer, anchor, word);
        let chip = theme().chip(role);
        for cell in [&buffer[at], &buffer[(at.0 - 1, at.1)]] {
            match chip.bg {
                Some(bg) => assert_eq!(cell.bg, bg, "{word}"),
                None => assert!(cell.modifier.contains(Modifier::REVERSED), "{word}"),
            }
        }
    }
    let since = position(&buffer, "firing", "21s");
    assert!(buffer[since].modifier.contains(dim()));
    let selected = theme().selected_row().bg.unwrap();
    let (_, y) = position(&buffer, "▌", "▌");
    for x in [1, 60, 97] {
        assert_eq!(buffer[(x, y)].bg, selected, "{x}");
    }
}

#[test]
fn the_selected_alert_detail_is_dim_labels_and_plain_values() {
    let buffer = render(observability(), 100, 30);

    for label in ["summary", "started", "severity"] {
        let at = position(&buffer, &format!("│{label} "), label);
        assert!(buffer[at].modifier.contains(dim()), "{label}");
    }
    let value = position(&buffer, "│summary", "peer");
    assert!(!buffer[value].modifier.contains(dim()));
    let started = position(&buffer, "│started", "13:41:46");
    assert!(!buffer[started].modifier.contains(dim()));
}

#[test]
fn every_panel_number_is_bold_and_its_words_dim() {
    let (buffer, _) = panel_rows(graphs());

    for (anchor, number, words) in [
        ("│ 0 active", "0", "active"),
        ("│ 41 series", "41", "series"),
        ("│ 200 lines", "200", "lines"),
    ] {
        let at = position(&buffer, anchor, number);
        assert!(buffer[at].modifier.contains(Modifier::BOLD), "{number}");
        assert_ne!(buffer[at].fg, bad(), "{number}");
        let at = position(&buffer, anchor, words);
        assert!(buffer[at].modifier.contains(dim()), "{words}");
        assert!(!buffer[at].modifier.contains(Modifier::BOLD), "{words}");
    }
}

#[test]
fn a_line_in_the_logs_view_has_a_dim_time_and_device_and_its_level_in_its_role() {
    let mut held = lab_lines();
    held.push((
        labels(&[("device", "srl1")]),
        loki_line(1, 0, "level=error msg=down"),
    ));
    let mut model = observability();
    model.apply(Update::LabLogs(Ok(held)));
    let buffer = render(after(model, &[KeyCode::Char(']')]), 100, 30);

    let level = position(&buffer, "level=", "error");
    assert_eq!(buffer[level].fg, bad());
    let (_, y) = level;
    for x in [3, 13] {
        assert!(buffer[(x, y)].modifier.contains(dim()), "{x}");
    }
    let text = position(&buffer, "level=error", "msg");
    assert!(!buffer[text].modifier.contains(dim()));
}

const ETHERNET: [&str; 2] = ["ethernet-1/1", "ethernet-1/2"];

fn made_up(name: &str, interfaces: &[&str], peers: &[&str]) -> Device {
    Device {
        name: name.to_string(),
        kind: None,
        site: None,
        role: None,
        asn: None,
        maintenance: false,
        interfaces: interfaces
            .iter()
            .map(|interface| Interface {
                name: interface.to_string(),
                role: None,
                address: None,
                expected_state: Some("up".to_string()),
            })
            .collect(),
        sessions: peers
            .iter()
            .map(|peer| Session {
                peer: peer.to_string(),
                afi_safi: None,
                expected_state: None,
                remote_as: None,
                expected_prefixes: None,
                reason: None,
            })
            .collect(),
    }
}

fn four_devices() -> Vec<Device> {
    vec![
        made_up(
            "srl1",
            &["ethernet-1/1", "ethernet-1/2", "lo0"],
            &["192.0.2.1", "192.0.2.3"],
        ),
        made_up("srl2", &ETHERNET, &["192.0.2.0", "192.0.2.5", "192.0.2.7"]),
        made_up("srl3", &ETHERNET, &[]),
        made_up("srl4", &ETHERNET, &[]),
    ]
}

fn four_metrics() -> Vec<Sample> {
    let mut samples = Vec::new();
    for (device, opers) in [
        ("srl1", [1.0, 1.0]),
        ("srl2", [1.0, 2.0]),
        ("srl3", [1.0, 1.0]),
    ] {
        for (name, oper) in ETHERNET.into_iter().zip(opers) {
            samples.extend(interface_samples(device, name, oper));
        }
    }
    for (device, peer, value) in [
        ("srl1", "192.0.2.1", 1.0),
        ("srl1", "192.0.2.3", 1.0),
        ("srl2", "192.0.2.0", 1.0),
        ("srl2", "192.0.2.5", 1.0),
        ("srl2", "192.0.2.7", 5.0),
    ] {
        samples.push(session_sample(device, peer, value));
    }
    samples
}

fn observability_metrics() -> Shell {
    let mut model = observability();
    model.apply(Update::Devices(Ok(four_devices())));
    model.apply(Update::Metrics(Ok(four_metrics())));
    after(model, &[KeyCode::Char('[')])
}

fn metrics_no_answer() -> Shell {
    let mut model = observability_metrics();
    model.apply(Update::Metrics(Err("refused".to_string())));
    model
}

fn metrics_book() -> Shell {
    let mut model = observability_book();
    model.apply(listing(
        0,
        ps(&[
            ("alertmanager", "running", 9093, "40 seconds ago"),
            ("prometheus", "running", 9090, "40 seconds ago"),
        ]),
    ));
    let mut devices = lab_vars_source(&PathBuf::from(BOOK_LAB).join("containerlab/lab_vars.yml"))
        .devices()
        .unwrap();
    devices.push(Device {
        name: "nobs-t-srl3".to_string(),
        ..devices[1].clone()
    });
    model.apply(Update::Devices(Ok(devices)));
    let mut samples = Vec::new();
    samples.extend(interface_samples("nobs-t-srl1", "ethernet-1/1", 1.0));
    samples.extend(interface_samples("nobs-t-srl2", "ethernet-1/1", 2.0));
    samples.push(session_sample("nobs-t-srl1", "192.0.2.1", 1.0));
    samples.push(session_sample("nobs-t-srl2", "192.0.2.0", 3.0));
    model.apply(Update::Metrics(Ok(samples)));
    after(model, &[KeyCode::Char('[')])
}

#[test]
fn the_metrics_view_frames_are_pinned() {
    golden("observability-metrics", observability_metrics);
    golden("observability-metrics-no-answer", metrics_no_answer);
    golden("observability-metrics-unknown", || {
        unpolled_again(observability_metrics())
    });
    golden("observability-metrics-down", || {
        stack_down(observability_metrics())
    });
    golden("observability-metrics-none", || {
        after(observability_none(), &[KeyCode::Char('[')])
    });
    pinned(metrics_book(), "observability-metrics-book", 60, 15);
}

fn without_bgp(samples: Vec<Sample>) -> Vec<Sample> {
    samples
        .into_iter()
        .filter(|sample| sample.labels["__name__"] != "bgp_oper_state")
        .collect()
}

#[test]
fn the_metrics_view_draws_the_bgp_column_only_when_the_metrics_have_bgp() {
    let mut without = observability_metrics();
    without.apply(Update::Metrics(Ok(without_bgp(four_metrics()))));
    let column = |screen: &[String]| screen.iter().any(|line| line.contains("BGP SESSIONS"));

    let with = lines(&render(observability_metrics(), 100, 30));
    let without = lines(&render(without, 100, 30));

    assert!(column(&with), "{}", with.join("\n"));
    assert!(!column(&without), "{}", without.join("\n"));
    assert!(
        without.iter().any(|line| line
            .split_whitespace()
            .collect::<Vec<_>>()
            .windows(3)
            .any(|words| words == ["DEVICE", "INTERFACES", "UP"])),
        "{}",
        without.join("\n")
    );
}

fn wave(base: f64, swing: f64) -> Vec<(i64, f64)> {
    let now = i64::try_from(CLOCK_SECONDS).unwrap();
    (0..60)
        .map(|step| {
            (
                now - 30 * (59 - step),
                base + swing * ((step / 2) % 7) as f64,
            )
        })
        .collect()
}

fn graphs() -> Shell {
    let mut model = observability_metrics();
    let device = |name: &str| Key::Device(name.to_string(), Series::TrafficIn);
    model.apply(Update::History(Ok(vec![
        (device("srl1"), wave(600_000.0, 200_000.0)),
        (device("srl2"), wave(300_000.0, 100_000.0)),
        (Key::Environment(Series::Firing), wave(0.0, 1.0)),
        (Key::Environment(Series::TimeSeries), wave(40.0, 1.0)),
        (Key::Environment(Series::LogLines), wave(0.5, 1.0)),
    ])));
    for seconds in [120, 60, 0] {
        let at = clock() - Duration::from_secs(seconds);
        model.tick(model.now(), at, (120, 30));
        model.apply(Update::Silences(Ok(Vec::new())));
    }
    model
}

#[test]
fn the_time_window_hint_follows_the_view_hint_with_data() {
    for (width, model) in [(120, graphs()), (120, observability()), (100, graphs())] {
        let screen = lines(&render(model, width, 30));

        let hints = screen.last().unwrap();
        assert!(hints.contains("[ ] view  "), "{hints}");
        assert!(hints.contains("- + time window"), "{hints}");
    }
}

#[test]
fn a_loki_answer_without_lines_in_the_window_says_zero_lines() {
    let mut model = observability();
    let now = i64::try_from(CLOCK_SECONDS).unwrap();
    model.apply(Update::History(Ok(vec![(
        Key::Environment(Series::LogLines),
        (0..60)
            .map(|step| (now - 30 * 60 + 30 * step, 0.0))
            .collect(),
    )])));

    let (_, [first, second]) = panel_rows(model);

    assert!(first.contains("│ 0 lines in 30m "), "{first}");
    assert!(second.contains("▁▁▁▁"), "{second}");
}

fn panel_rows(model: Shell) -> (Buffer, [String; 2]) {
    let buffer = render(model, 120, 30);
    let screen = lines(&buffer);
    let top = screen
        .iter()
        .position(|line| line.starts_with("╭ alerts "))
        .unwrap();
    let rows = [screen[top + 1].clone(), screen[top + 2].clone()];
    (buffer, rows)
}

#[test]
fn the_metrics_view_with_graphs_frames_are_pinned() {
    pinned(graphs(), "observability-metrics-graphs", 120, 30);
    pinned(graphs(), "observability-metrics-graphs", 80, 24);
    pinned(graphs(), "observability-metrics-graphs", 150, 40);
}

#[test]
fn the_traffic_chart_is_at_most_eight_rows_with_four_heights_and_its_times() {
    let screen = lines(&render(graphs(), 150, 40));
    let heading = screen
        .iter()
        .position(|line| line.contains("srl1 · traffic in, bit/s"))
        .unwrap();
    let times = screen
        .iter()
        .position(|line| line.contains("13:12") && line.contains("13:42"))
        .unwrap();

    assert!(times - heading <= 8, "{}", screen.join("\n"));
    for height in ["1.8M", "1.2M", "600k", "0"] {
        assert!(
            screen[heading + 1..times]
                .iter()
                .any(|line| line.starts_with(&format!("│{height}"))),
            "{height}\n{}",
            screen.join("\n")
        );
    }
    assert!(screen[times].contains("13:27"), "{}", screen[times]);
}

#[test]
fn a_device_with_one_traffic_point_says_collecting_data_in_place_of_the_chart() {
    let mut model = observability_metrics();
    let now = i64::try_from(CLOCK_SECONDS).unwrap();
    model.apply(Update::History(Ok(vec![(
        Key::Device("srl1".to_string(), Series::TrafficIn),
        vec![(now - 30, 500_000.0)],
    )])));

    let screen = lines(&render(model, 120, 30));

    let heading = screen
        .iter()
        .position(|line| line.contains("srl1 · traffic in, bit/s"))
        .unwrap();
    assert!(
        screen[heading + 1].starts_with("│collecting data "),
        "{}",
        screen.join("\n")
    );
}

#[test]
fn each_panel_shows_its_number_and_a_small_graph_when_it_has_data() {
    let (buffer, [first, second]) = panel_rows(graphs());

    for shown in [
        "│ 2 firing  1 silenced ",
        "│ 0 active ",
        "│ 41 series  3 of 4 devices ",
        "│ 200 lines in 30m ",
    ] {
        assert!(first.contains(shown), "{shown}\n{first}");
    }
    assert!(!second.contains("no data yet"), "{second}");
    assert!(second.contains('▁') && second.contains('█'), "{second}");
    let at = position(&buffer, "2 firing", "2");
    assert_eq!(buffer[at].fg, bad());
    assert!(buffer[at].modifier.contains(Modifier::BOLD));
}

#[test]
fn a_panel_graph_with_short_history_fills_its_cell_with_a_dim_baseline() {
    let (buffer, [_, second]) = panel_rows(graphs());

    let silences = second.split("││").nth(1).unwrap();
    let graph = silences.trim();
    assert_eq!(graph, "▁".repeat(graph.chars().count()), "{second}");
    assert_eq!(
        silences.chars().count(),
        graph.chars().count() + 2,
        "{second}"
    );
    let start = position(&buffer, "││ ▁", "▁");
    assert!(buffer[start].modifier.contains(dim()), "{second}");
}

#[test]
fn a_panel_without_data_says_so_in_words() {
    let (_, [first, second]) = panel_rows(observability());

    assert!(first.contains("│ 2 firing "), "{first}");
    assert_eq!(first.matches("│ no data yet ").count(), 2, "{first}");
    assert_eq!(second.matches("│ no data yet ").count(), 2, "{second}");
}

#[test]
fn a_panel_of_a_back_end_not_reached_says_its_state_and_draws_no_graph() {
    let (_, [down, empty]) = panel_rows(observability_down());
    let (_, [refused, _]) = panel_rows(observability_no_answer());

    assert_eq!(
        down.matches("│ ○ the environment is down ").count(),
        4,
        "{down}"
    );
    assert!(
        empty.chars().all(|cell| cell == '│' || cell == ' '),
        "{empty}"
    );
    assert_eq!(refused.matches("│ ○ no answer ").count(), 2, "{refused}");
}

#[test]
fn the_metrics_rows_draw_a_bar_per_count_and_a_small_graph_of_the_traffic() {
    let screen = lines(&render(graphs(), 120, 30));
    let row = |name: &str| {
        screen
            .iter()
            .find(|line| line.contains(&format!(" {name} ")))
            .unwrap()
            .clone()
    };

    assert!(
        screen
            .iter()
            .any(|line| line
                .contains("DEVICE  INTERFACES UP  BGP SESSIONS UP  TRAFFIC IN, LAST 30m")),
        "{}",
        screen.join("\n")
    );
    assert!(
        row("srl1").starts_with("│▌ ● srl1    █████████ 2/2"),
        "{}",
        row("srl1")
    );
    assert!(row("srl1")
        .trim_end_matches(['›', '│', ' '])
        .ends_with(" 800k"));
    assert!(
        row("srl3").contains("2/2  —") && !row("srl3").contains("0/0"),
        "{}",
        row("srl3")
    );
    assert!(row("srl4").contains("srl4    no data"), "{}", row("srl4"));
}

#[test]
fn the_selected_device_has_a_chart_of_its_traffic_drawn_in_braille() {
    let screen = lines(&render(graphs(), 120, 30));
    let heading = screen
        .iter()
        .position(|line| line.contains("srl1 · traffic in, bit/s   last 30 minutes"))
        .unwrap();

    assert!(
        screen[heading].contains("max 1.8M  now 800k"),
        "{}",
        screen[heading]
    );
    let braille = screen[heading + 1..]
        .iter()
        .flat_map(|line| line.chars())
        .filter(|cell| ('\u{2801}'..='\u{28ff}').contains(cell))
        .count();
    assert!(braille > 10, "{}", screen.join("\n"));
}

#[test]
fn without_colour_and_with_ascii_marks_the_panels_and_rows_still_read() {
    let mut model = graphs();
    model.set_theme(Theme::new(Depth::NoColor).with_ascii(true));
    let screen = lines(&render(model, 120, 30));
    let bottom = screen
        .iter()
        .rposition(|line| line.starts_with('╰'))
        .unwrap();
    let drawn: Vec<String> = screen[2..=bottom]
        .iter()
        .map(|line| {
            line.chars()
                .filter(|cell| !('\u{2500}'..='\u{257f}').contains(cell))
                .collect()
        })
        .collect();

    for line in &drawn {
        assert!(line.is_ascii(), "{line}");
    }
    let all = drawn.join("\n");
    for shown in [
        "2 firing",
        "41 series",
        "200 lines",
        "> * srl1",
        "##### 2/2",
        "800k",
        "1.8M",
    ] {
        assert!(all.contains(shown), "{shown}\n{all}");
    }
}

#[test]
fn a_narrow_screen_folds_the_panels_into_one_line_with_bold_numbers() {
    let buffer = render(graphs(), 60, 15);
    let screen = lines(&buffer);

    assert_eq!(
        screen[2],
        " alerts 2 firing · silences 0 · 41 series · logs 200 in 30m"
    );
    let at = position(&buffer, "logs", "200");
    assert!(buffer[at].modifier.contains(Modifier::BOLD));
    assert!(!buffer[(1, 2)].modifier.contains(Modifier::BOLD));
}

#[test]
fn the_overview_draws_the_bgp_sessions_only_when_found_and_in_the_source_of_truth() {
    let overview = |sessions: bool, samples: Vec<Sample>| {
        let source =
            Fixed::from_lab_vars(&lab_vars::read(&fs::read_to_string(ENV_ONE).unwrap()).unwrap());
        let mut devices = source.devices().unwrap();
        if !sessions {
            devices[0].sessions.clear();
        }
        let mut model = model_with(false, false, Some(Arc::new(source)), None);
        press(&mut model, KeyCode::Char('1'));
        model.apply(Update::Devices(Ok(devices)));
        model.apply(Update::Metrics(Ok(samples)));
        lines(&render(model, 100, 30)).join("\n")
    };
    let section =
        |screen: &str| screen.contains("││ BGP sessions   ") || screen.contains("10.1.99.2 ");

    let found = overview(true, metrics());
    let not_found = overview(true, without_bgp(metrics()));
    let no_sessions = overview(false, metrics());

    assert!(section(&found), "{found}");
    assert!(!section(&not_found), "{not_found}");
    assert!(!section(&no_sessions), "{no_sessions}");
}

#[test]
fn the_bgp_cell_of_a_row_is_the_overview_count_of_that_device() {
    let overview = lines(&render(devices_model(), 100, 30));
    let view = lines(&render(
        after(observability(), &[KeyCode::Char('[')]),
        100,
        30,
    ));

    let counted = overview
        .iter()
        .any(|line| line.contains("││ BGP sessions   3 intended   2 established "));
    assert!(counted, "{}", overview.join("\n"));
    let row = view
        .iter()
        .find(|line| line.starts_with("│▌ ● srl1 "))
        .unwrap();
    assert!(row.contains("░░░░ 2/3 "), "{row}");
}

#[test]
fn the_overview_keeps_the_down_session_in_sight_beside_one_that_was_not_read() {
    let mut samples = metrics();
    samples.retain(|sample| {
        sample.labels["device"] != "srl1"
            || sample
                .labels
                .get("peer_address")
                .is_none_or(|peer| peer == "10.1.2.2")
    });
    samples.push(session_sample("srl1", "10.1.7.2", 2.0));

    for (width, height) in [(80, 24), (100, 30)] {
        let mut model = devices_model();
        model.apply(Update::Metrics(Ok(samples.clone())));
        let screen = lines(&render(model, width, height)).join("\n");

        assert!(
            screen.contains("││ BGP sessions   3 intended   1 —   1 down … "),
            "{width}x{height}\n{screen}"
        );
    }
}

#[test]
fn a_stopped_stack_shows_the_sessions_of_an_earlier_answer_as_not_read() {
    let (_, screen) = graph_rows(stack_down(devices_model()));

    let row = graph_row(&screen, "BGP sessions").unwrap();
    assert!(
        row.trim_end_matches(['│', ' '])
            .ends_with("│ BGP sessions   3 intended   3 —"),
        "{row}"
    );
}

#[test]
fn the_session_count_of_a_device_without_a_bgp_value_is_a_dash_and_without_an_answer_a_question_mark(
) {
    let without = |left_out: fn(&Sample) -> bool| -> Result<Vec<Sample>, String> {
        Ok(metrics()
            .into_iter()
            .filter(|sample| sample.labels["device"] != "srl1" || !left_out(sample))
            .collect())
    };
    let no_bgp = without(|sample| sample.labels["__name__"] == "bgp_oper_state");
    let no_series = without(|_| true);
    let one_missing = without(|sample| {
        sample
            .labels
            .get("peer_address")
            .is_some_and(|peer| peer == "10.1.99.2")
    });
    let no_answer = Err("refused".to_string());

    for (samples, graph, cell) in [
        (no_bgp, "—", "2/2  — "),
        (no_series, "—", "no data "),
        (one_missing, "2 of 3", " 2/3 "),
        (no_answer, "?", "?              ? "),
    ] {
        let mut overview = devices_model();
        overview.apply(Update::Metrics(samples.clone()));
        let (_, screen) = graph_rows(overview);
        let graphed = graph_row(&screen, "BGP sessions up").unwrap();

        let mut view = after(observability(), &[KeyCode::Char('[')]);
        view.apply(Update::Metrics(samples));
        let screen = lines(&render(view, 100, 30));
        let listed = screen
            .iter()
            .find(|line| line.starts_with('│') && line.contains(" srl1 "))
            .unwrap();
        let shown = [
            graphed.contains(&format!("│ BGP sessions up   {graph} ")),
            listed.contains(cell),
        ];
        assert_eq!(shown, [true; 2], "{graph}, {cell}\n{graphed}\n{listed}");
    }
}

fn steps(first: f64, then: f64) -> Vec<(i64, f64)> {
    let now = i64::try_from(CLOCK_SECONDS).unwrap();
    (0..60)
        .map(|step| {
            let value = if step < 40 { first } else { then };
            (now - 30 * (59 - step), value)
        })
        .collect()
}

fn with_graphs(mut model: Shell) -> Shell {
    let device = |series| Key::Device("srl1".to_string(), series);
    model.apply(Update::History(Ok(vec![
        (device(Series::InterfacesUp), steps(2.0, 1.0)),
        (device(Series::TrafficIn), wave(600_000.0, 200_000.0)),
        (device(Series::TrafficOut), wave(200_000.0, 50_000.0)),
        (device(Series::Good(NamesKind::Bgp)), steps(3.0, 2.0)),
    ])));
    model
}

fn graph_rows(model: Shell) -> (Buffer, String) {
    let buffer = render(model, 120, 30);
    let screen = lines(&buffer).join("\n");
    (buffer, screen)
}

fn graph_row<'a>(screen: &'a str, label: &str) -> Option<&'a str> {
    screen
        .lines()
        .find(|line| line.contains(&format!("│ {label} ")))
}

#[test]
fn the_device_overview_with_graphs_frame_is_pinned() {
    pinned(
        with_graphs(devices_model()),
        "devices-overview-graphs",
        120,
        30,
    );
    pinned(
        with_graphs(devices_model()),
        "devices-overview-graphs",
        150,
        40,
    );
}

#[test]
fn a_wide_device_overview_draws_its_graphs_right_of_the_facts_on_the_same_rows() {
    let buffer = render(with_graphs(devices_model()), 150, 40);

    let kind = position(&buffer, "││ kind", "kind");
    let role = position(&buffer, "││ kind", "role");
    let graphs = position(&buffer, "││ kind", "Graphs");
    let traffic = position(&buffer, "││ ", "traffic in ");
    assert_eq!(graphs.1, kind.1);
    assert!(graphs.0 > role.0 + 4, "{graphs:?} {role:?}");
    assert_eq!(traffic.0, graphs.0);
    assert!(traffic.1 < position(&buffer, "││ ", "BGP sessions  ").1);
}

#[test]
fn a_wide_device_overview_gives_the_left_side_room_for_the_whole_alert_line() {
    let screen = lines(&render(with_graphs(devices_model()), 150, 40));

    let alert = screen
        .iter()
        .find(|line| line.contains("▲ BgpSessionNotUp"))
        .unwrap();
    assert!(alert.contains(" warning    firing for 21s"), "{alert}");
    assert!(!alert.contains('…'), "{alert}");
}

#[test]
fn a_wide_device_overview_with_a_long_alert_draws_graphs_of_20_cells_and_the_alert_whole() {
    let rows = lines(&render(with_graphs(devices_model()), 150, 40));

    let screen = rows.join("\n");
    for label in [
        "interfaces up  ",
        "traffic in  ",
        "traffic out  ",
        "BGP sessions up  ",
    ] {
        let graph = rows
            .iter()
            .find(|row| row.contains(label))
            .unwrap_or_else(|| panic!("{label}\n{screen}"));
        let bars = graph.chars().filter(|sign| "▁▂▃▄▅▆▇█".contains(*sign));
        assert!(bars.count() >= 20, "{label}\n{screen}");
    }
    assert!(
        rows.iter()
            .any(|row| row.contains("││ kind ") && row.contains(" Graphs ")),
        "{screen}"
    );
    assert!(
        screen.contains("││ ▲ BgpSessionNotUp 10.1.99.2    warning    firing for 21s "),
        "{screen}"
    );
}

#[test]
fn a_device_overview_at_100_columns_stays_one_column() {
    let buffer = render(with_graphs(devices_model()), 100, 30);

    let kind = position(&buffer, "││ kind", "kind");
    let graphs = position(&buffer, "││ Graphs", "Graphs");
    assert_eq!(graphs.0, kind.0);
    assert!(graphs.1 > kind.1);
}

#[test]
fn the_device_overview_draws_a_small_graph_per_series_under_a_bold_heading() {
    let (buffer, screen) = graph_rows(with_graphs(devices_model()));

    let heading = position(&buffer, "││ Graphs", "Graphs");
    assert!(buffer[heading].modifier.contains(Modifier::BOLD));
    for label in [
        "interfaces up",
        "traffic in",
        "traffic out",
        "BGP sessions up",
    ] {
        let row = graph_row(&screen, label).unwrap_or_else(|| panic!("{label}\n{screen}"));
        assert!(
            row.contains(['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']),
            "{row}"
        );
    }
    let value = position(&buffer, "││ interfaces up", "2 of 2");
    assert!(buffer[value].modifier.contains(Modifier::BOLD));
}

#[test]
fn a_small_graph_reaches_the_right_padding_of_its_box() {
    let (_, screen) = graph_rows(with_graphs(devices_model()));
    let heading = graph_row(&screen, "Graphs").unwrap();
    let edge = heading.chars().count();
    assert!(heading.ends_with("last 30m│"), "{heading}");

    for label in [
        "interfaces up",
        "traffic in",
        "traffic out",
        "BGP sessions up",
    ] {
        let row = graph_row(&screen, label).unwrap();
        let end: Vec<char> = row.chars().rev().take(2).collect();
        assert_eq!(row.chars().count(), edge, "{row}");
        assert!(
            ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'].contains(&end[1]),
            "{row}"
        );
    }
}

#[test]
fn the_device_overview_draws_traffic_only_with_data_and_a_kind_only_when_found() {
    let (_, without_history) = graph_rows(devices_model());
    let mut not_found = with_graphs(devices_model());
    not_found.apply(Update::Metrics(Ok(without_bgp(metrics()))));
    let (_, not_found) = graph_rows(not_found);

    assert!(graph_row(&without_history, "traffic in").is_none());
    assert!(graph_row(&without_history, "traffic out").is_none());
    let up = graph_row(&without_history, "interfaces up").unwrap();
    assert!(up.contains("no data yet"), "{up}");
    assert!(graph_row(&not_found, "BGP sessions up").is_none());
    assert!(graph_row(&not_found, "traffic in").is_some());
}

#[test]
fn without_colour_and_with_ascii_marks_the_device_overview_still_reads() {
    let mut model = with_graphs(devices_model());
    model.set_theme(Theme::new(Depth::NoColor).with_ascii(true));
    let (buffer, screen) = graph_rows(model);
    let pane: Vec<String> = screen
        .lines()
        .filter_map(|line| line.split("││").nth(1))
        .map(|pane| pane.trim_end_matches('│').to_string())
        .collect();

    for line in &pane {
        let unicode = |cell: char| ['●', '○', '▲'].contains(&cell) || ('▁'..='█').contains(&cell);
        assert!(!line.chars().any(unicode), "{line}");
    }
    let all = pane.join("\n");
    for shown in [
        "Graphs",
        "interfaces up     2 of 2   #",
        "* 10.1.99.2",
        "active  expected established",
        "^ BgpSessionNotUp 10.1.99.2    warning ",
    ] {
        assert!(all.contains(shown), "{shown}\n{all}");
    }
    let chip = position(&buffer, "BgpSessionNotUp 10.1.99.2   ", "warning");
    assert!(buffer[chip].modifier.contains(Modifier::REVERSED));
}

#[test]
fn the_unmet_session_row_has_the_bad_background_and_the_severity_is_a_chip() {
    let (buffer, screen) = graph_rows(with_graphs(devices_model()));

    let row = screen
        .lines()
        .find(|line| line.contains("10.1.99.2  ipv4"))
        .unwrap();
    assert!(row.contains("active  expected established"), "{row}");
    let bad = theme().attention(Role::Bad).bg;
    let (x, y) = position(&buffer, "10.1.99.2  ipv4", "10.1.99.2");
    assert_eq!(buffer[(x, y)].bg, bad.unwrap());
    assert_eq!(buffer[(x + 40, y)].bg, bad.unwrap());
    let (x, y) = position(&buffer, "10.1.2.2", "10.1.2.2");
    assert_ne!(Some(buffer[(x, y)].bg), bad);
    let chip = position(&buffer, "BgpSessionNotUp 10.1.99.2   ", "warning");
    assert_eq!(Some(buffer[chip].bg), theme().chip(Role::Warning).bg);
}

#[test]
fn the_overview_headings_are_bold_and_its_labels_dim() {
    let (buffer, _) = graph_rows(with_graphs(devices_model()));

    for heading in ["Alerts", "BGP sessions", "Graphs"] {
        let at = position(&buffer, &format!("││ {heading}"), heading);
        assert!(buffer[at].modifier.contains(Modifier::BOLD), "{heading}");
    }
    for label in ["kind", "site", "maintenance", "seen"] {
        let at = position(&buffer, "││", label);
        assert!(buffer[at].modifier.contains(dim()), "{label}");
        assert!(!buffer[at].modifier.contains(Modifier::BOLD), "{label}");
    }
}

#[test]
fn the_timeline_has_a_header_a_dim_time_and_the_kind_as_a_chip() {
    let buffer = render(on_tab(2), 100, 30);

    let header = position(&buffer, "││", "TIME");
    assert!(buffer[header].modifier.contains(Modifier::BOLD));
    let time = position(&buffer, "▌ ", "13:41:46");
    assert!(buffer[time].modifier.contains(dim()));
    let kind = position(&buffer, "13:41:46", "alert");
    assert_eq!(Some(buffer[kind].bg), theme().chip(Role::Bad).bg);
    assert_eq!(
        Some(buffer[(kind.0 - 1, kind.1)].bg),
        theme().chip(Role::Bad).bg
    );
}

#[test]
fn a_device_log_line_has_a_dim_time_and_its_level_word_in_its_role() {
    let mut model = on_tab(3);
    model.apply(Update::DeviceLogs(
        "srl1".to_string(),
        Ok(vec![LokiLine {
            nanoseconds: 1_794_231_723_000_000_000,
            text: "level=error msg=\"peer down\"".to_string(),
        }]),
    ));
    let buffer = render(model, 100, 30);

    let time = position(&buffer, "││", "13:42:03");
    assert!(buffer[time].modifier.contains(dim()));
    let word = position(&buffer, "level=", "error");
    assert_eq!(buffer[word].fg, bad());
    let key = position(&buffer, "13:42:03", "level=");
    assert_eq!(buffer[key].fg, Color::Reset);
}

#[test]
fn a_short_row_is_yellow_and_a_full_row_is_not() {
    let buffer = render(observability_metrics(), 100, 30);

    for (device, yellow) in [("srl1", false), ("srl2", true), ("srl3", false)] {
        let at = position(&buffer, device, "█");
        assert_eq!(buffer[at].fg == warning(), yellow, "{device}");
        assert_eq!(buffer[at].fg == good(), !yellow, "{device}");
    }
}

#[test]
fn the_metrics_view_of_a_lab_without_a_device_says_what_is_missing_in_grey() {
    let model = after(
        without_a_device(),
        &[KeyCode::Char('3'), KeyCode::Char('[')],
    );
    let buffer = render(model, 100, 30);
    let note = "no devices";

    let at = position(&buffer, note, note);
    assert!(buffer[at].modifier.contains(dim()));
}

#[test]
fn the_devices_of_the_chooser_say_there_is_no_source_of_truth_in_grey() {
    let model = after(sonda_only_stack(), &[KeyCode::Char('1')]);
    let buffer = render(model, 100, 30);
    let note = "no source of truth";

    let at = position(&buffer, note, note);
    assert!(buffer[at].modifier.contains(dim()));
}

#[test]
fn a_no_data_row_is_grey() {
    let buffer = render(observability_metrics(), 100, 30);

    for (device, grey) in [("srl3", false), ("srl4", true)] {
        let at = position(&buffer, device, device);
        let dim = buffer[at].modifier.contains(dim());
        assert_eq!(dim, grey, "{device}");
    }
}

#[test]
fn both_alert_borders_say_unknown_before_the_first_answer_and_after_x() {
    let first = after(model_with(false, false, None, None), &[KeyCode::Char('3')]);
    let dismissed = after(observability_no_answer(), &[KeyCode::Char('x')]);
    for (model, metrics) in [(first, "○ ?"), (dismissed, "● ok")] {
        let screen = lines(&render(model, 60, 15));
        let border = |corner: char| {
            let line = screen.iter().find(|line| line.starts_with(corner)).unwrap();
            line.split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(border('╭'), "╭ Alerts ?");
        let bottom = screen.iter().find(|line| line.starts_with('╰')).unwrap();
        assert!(
            bottom.starts_with(&format!("╰ metrics {metrics}  logs ● ok  alerts ○ ? ─")),
            "{bottom}"
        );
    }
}

#[test]
fn the_observability_view_names_no_view_kind_or_key_that_is_not_built() {
    let builds: [fn() -> Shell; 13] = [
        observability,
        observability_none,
        observability_down,
        observability_unknown,
        observability_no_answer,
        observability_book,
        observability_empty,
        observability_logs,
        logs_no_answer,
        logs_unknown,
        logs_down,
        logs_none,
        || paused(observability_logs()),
    ];
    for build in builds {
        for (width, height) in SIZES {
            let screen = lines(&render(build(), width, height)).join("\n");
            for word in ["Tab view", "Tab focus"] {
                assert!(!screen.contains(word), "{word}\n{screen}");
            }
        }
    }
}

#[test]
fn the_too_small_frame_is_pinned() {
    pinned(model(false, false), "too-small", 59, 15);
}

#[test]
fn paused_logs_scroll_back_by_the_offset() {
    let mut model = logs_model(true);
    press(&mut model, KeyCode::Char('k'));

    let screen = lines(&render(model, 120, 30)).join("\n");

    assert!(screen.contains("ts=13:42:01 msg=\"ring"), "{screen}");
    assert!(!screen.contains("msg=\"Loki"), "{screen}");
}

#[test]
fn the_state_colours_are_fixed() {
    let buffer = render(model(false, false), 120, 30);
    let cell = |anchor: &str, needle: &str| {
        let (x, y) = position(&buffer, anchor, needle);
        buffer[(x, y)].clone()
    };
    let mut chooser = model(false, false);
    press(&mut chooser, KeyCode::Char('e'));
    let chooser = render(chooser, 100, 30);

    assert_eq!(cell("grafana", "running").fg, good());
    assert_eq!(buffer_cell(&chooser, "autocon5", "up 7/7").fg, good());
    assert_eq!(buffer_cell(&chooser, "demo", "down 0/3").fg, bad());
}

#[test]
fn the_bar_takes_only_the_gutter_and_the_row_keeps_its_own_mark() {
    let before = lines(&render(devices_model(), 100, 30)).join("\n");
    let mut moved = devices_model();
    press(&mut moved, KeyCode::Char('j'));
    let after = lines(&render(moved, 100, 30)).join("\n");

    assert!(before.contains("│ ● srl2 "), "{before}");
    assert!(after.contains("│▌● srl2 "), "{after}");
}

#[test]
fn the_device_colours_are_fixed() {
    let buffer = render(devices_model(), 100, 30);
    let cell = |anchor: &str, needle: &str| {
        let (x, y) = position(&buffer, anchor, needle);
        buffer[(x, y)].clone()
    };

    assert_eq!(cell("srl1", "degraded").fg, warning());
    assert_eq!(cell("srl2", "ok").fg, good());
    assert_eq!(cell("● srl2", "●").fg, warning());
    assert!(cell("● ok", "—").modifier.contains(dim()));
    assert_eq!(cell("BgpSessionNotUp  srl1", "firing").fg, bad());
    assert!(cell("BgpSessionNotUp  srl1", "silenced")
        .modifier
        .contains(dim()));
    assert_eq!(cell("10.1.99.2", "active").fg, warning());
    assert!(cell("10.1.99.2", "expected").modifier.contains(dim()));
    assert_eq!(cell("10.1.2.2", "up").fg, good());
}

fn mark_and_word(buffer: &Buffer, anchor: &str, marked: &str) -> [ratatui::buffer::Cell; 2] {
    let (x, y) = position(buffer, anchor, marked);
    [buffer[(x, y)].clone(), buffer[(x + 2, y)].clone()]
}

#[test]
fn a_state_is_a_coloured_mark_and_its_word() {
    let devices = render(devices_model(), 100, 30);
    let mut chooser = model(false, false);
    press(&mut chooser, KeyCode::Char('e'));
    let chooser = render(chooser, 100, 30);

    for (buffer, anchor, marked, colour) in [
        (&devices, "srl2", "● ok", good()),
        (&devices, "srl1", "● degraded", warning()),
        (&devices, "srl1 ", "▲ 1", warning()),
        (&chooser, "demo", "● down 0/3", bad()),
        (&chooser, "autocon5", "● up 7/7", good()),
    ] {
        for cell in mark_and_word(buffer, anchor, marked) {
            assert_eq!(cell.fg, colour, "{anchor} {marked}");
        }
    }
    assert!(buffer_cell(&devices, "● degraded", "—")
        .modifier
        .contains(dim()));
    assert_eq!(buffer_cell(&devices, "│ ● srl2", "●").fg, warning());
}

#[test]
fn a_device_alert_count_is_a_red_triangle_only_when_an_alert_is_critical() {
    let count_colour = |model: Shell| {
        let buffer = render(model, 100, 30);
        mark_and_word(&buffer, "srl1 ", "▲ 1").map(|cell| cell.fg)
    };
    let mut critical = devices_model();
    let mut raised = alerts();
    raised[0]
        .labels
        .insert("severity".to_string(), "critical".to_string());
    critical.apply(Update::Alerts(Ok(raised)));

    assert_eq!(count_colour(devices_model()), [warning(); 2]);
    assert_eq!(count_colour(critical), [bad(); 2]);
}

#[test]
fn a_differing_interface_keeps_the_state_colours_and_draws_the_rest_yellow() {
    let buffer = render(on_tab(1), 100, 30);
    let row = "ethernet-1/11";

    assert_eq!(buffer_cell(&buffer, row, row).fg, warning());
    assert_eq!(buffer_cell(&buffer, row, "down").fg, warning());
    for cell in mark_and_word(&buffer, row, "● up") {
        assert_eq!(cell.fg, good());
    }
    for cell in mark_and_word(&buffer, row, "● down") {
        assert_eq!(cell.fg, bad());
    }
}

fn buffer_cell(buffer: &Buffer, anchor: &str, needle: &str) -> ratatui::buffer::Cell {
    buffer[position(buffer, anchor, needle)].clone()
}

#[test]
fn an_unknown_health_is_a_hollow_dim_mark_and_a_question_mark() {
    let source =
        Fixed::from_lab_vars(&lab_vars::read(&fs::read_to_string(ENV_ONE).unwrap()).unwrap());
    let devices = source.devices().unwrap();
    let mut model = model_with(false, false, Some(Arc::new(source)), None);
    press(&mut model, KeyCode::Char('1'));
    model.apply(Update::Devices(Ok(devices)));
    model.apply(Update::Metrics(Err("cannot reach http://x".to_string())));
    press(&mut model, KeyCode::Char('x'));

    let buffer = render(model, 100, 30);

    for cell in mark_and_word(&buffer, "srl1", "○ unknown") {
        assert!(cell.modifier.contains(dim()));
    }
}

#[test]
fn every_alert_row_starts_with_the_triangle_of_its_state() {
    for (width, height, firing, silenced) in [
        (
            100,
            30,
            "│  ▲ BgpSessionNotUp  srl1  firing      ›",
            "│  ▲ BgpSessionNotUp  srl1  silenced    ›",
        ),
        (60, 15, "│ ▲ srl1  BgpSessio", "│ ▲ srl1  BgpSessio"),
    ] {
        let screen = lines(&render(devices_model(), width, height));
        let alerts = screen
            .iter()
            .skip_while(|line| !line.starts_with("├ alerts"))
            .skip(1)
            .take(2)
            .collect::<Vec<_>>();
        assert!(alerts[0].starts_with(firing), "{}", screen.join("\n"));
        assert!(alerts[1].starts_with(silenced), "{}", screen.join("\n"));
    }
}

#[test]
fn the_device_overview_says_maintenance_with_its_mark() {
    let model = after(devices_model(), &[KeyCode::Char('j')]);

    let buffer = render(model, 100, 30);

    for cell in mark_and_word(&buffer, "││", "● maintenance") {
        assert_eq!(cell.fg, warning());
    }
}

#[test]
fn an_ascii_locale_draws_ascii_marks_and_no_unicode_mark() {
    let ascii = |mut model: Shell| {
        model.set_theme(theme().with_ascii(true));
        lines(&render(model, 100, 30)).join("\n")
    };
    let screens = [
        ascii(devices_model()),
        ascii(model(false, false)),
        ascii(observability()),
        ascii(lab_model()),
    ];

    for screen in &screens {
        assert!(!screen.contains(['●', '○', '▲']), "{screen}");
    }
    let all = screens.join("\n");
    for mark in ["* ok", "* degraded", "* running"] {
        assert!(all.contains(mark), "{mark}\n{all}");
    }
    assert!(screens[2].contains(" firing "), "{}", screens[2]);
}

#[test]
fn the_tabs_of_a_device_carry_their_counts() {
    let screen = lines(&render(on_tab(1), 100, 30)).join("\n");

    assert!(screen.contains(" Interfaces 4   Timeline "), "{screen}");
}

#[test]
fn the_overview_draws_no_judgement_from_unknown_data() {
    let overview = |metrics: Result<Vec<Sample>, String>, alerts: Option<Vec<Alert>>| {
        let source =
            Fixed::from_lab_vars(&lab_vars::read(&fs::read_to_string(ENV_ONE).unwrap()).unwrap());
        let devices = source.devices().unwrap();
        let mut model = model_with(false, false, Some(Arc::new(source)), None);
        press(&mut model, KeyCode::Char('1'));
        model.apply(Update::Devices(Ok(devices)));
        model.apply(Update::Metrics(metrics));
        if let Some(alerts) = alerts {
            model.apply(Update::Alerts(Ok(alerts)));
        }
        lines(&render(model, 100, 30)).join("\n")
    };

    let failed = overview(Err("cannot reach http://x".to_string()), None);
    let empty = overview(Ok(Vec::new()), None);
    let answered = overview(Ok(metrics()), Some(Vec::new()));

    for screen in [&failed, &empty] {
        assert!(!screen.contains("expected established"), "{screen}");
        assert!(screen.contains("││ ? "), "{screen}");
    }
    assert!(answered.contains("expected established"), "{answered}");
    assert!(answered.contains("││ none "), "{answered}");
}

#[test]
fn the_timeline_counts_line_follows_the_window() {
    let timeline_after = |keys: &str| {
        let mut model = on_tab(2);
        for key in keys.chars() {
            press(&mut model, KeyCode::Char(key));
        }
        lines(&render(model, 100, 30))
    };

    let narrower = timeline_after("-");
    let wider = timeline_after("-++");

    assert!(
        narrower.iter().any(|row| row.contains("last 15m")),
        "{narrower:#?}"
    );
    assert!(
        wider.iter().any(|row| row.contains("last 1h")),
        "{wider:#?}"
    );
}

#[test]
fn draw_in_draws_inside_its_area_and_nowhere_else() {
    let at = Instant::now();
    let mut sonda = data::Model::new("http://127.0.0.1:18122".to_string());
    sonda.apply(data::Update {
        at,
        list: Ok(SCENARIOS.to_string()),
        selected: None,
    });
    let area = Rect::new(10, 5, 40, 10);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();

    terminal
        .draw(|frame| view::draw_in(frame, area, &sonda, at, None, None, theme()))
        .unwrap();

    let buffer = terminal.backend().buffer();
    let inside: String = (area.y..area.bottom())
        .flat_map(|y| (area.x..area.right()).map(move |x| (x, y)))
        .map(|(x, y)| buffer[(x, y)].symbol())
        .collect();
    assert!(inside.contains("NAME"), "{inside}");
    let stray: Vec<(u16, u16)> = (0..24)
        .flat_map(|y| (0..80).map(move |x| (x, y)))
        .filter(|(x, y)| !area.contains(Position::new(*x, *y)) && buffer[(*x, *y)].symbol() != " ")
        .collect();
    assert!(stray.is_empty(), "{stray:?}");
}

#[derive(Clone, Copy)]
enum Corner {
    Title(&'static str),
    At([(usize, usize); 2]),
}

type State = (&'static str, fn() -> Shell, Corner);

fn after(mut model: Shell, keys: &[KeyCode]) -> Shell {
    for key in keys {
        press(&mut model, *key);
    }
    model
}

fn sonda_only_stack() -> Shell {
    sonda_opened_among(vec![sonda_only()])
}

fn sonda_opened_among(stacks: Vec<Stack>) -> Shell {
    Shell::new(Start {
        chooser: false,
        ..begin(None, stacks, Workbench::Services)
    })
}

fn lab_without_a_chapter() -> Shell {
    let dir = PathBuf::from(BOOK_LAB);
    let lab = locate(&dir, Some(&dir)).unwrap();
    let model = Shell::new(Start {
        chooser: false,
        ..begin(Some(lab), Vec::new(), Workbench::Lab)
    });
    after(model, &[KeyCode::Tab, KeyCode::Tab])
}

#[test]
fn the_box_with_the_focus_draws_the_only_double_border_in_every_state() {
    use Corner::{At, Title};
    use KeyCode::{Char, Enter, Esc, Tab};
    let states: [State; 34] = [
        (
            "chooser",
            || model(true, false),
            Title(" environments found "),
        ),
        (
            "services overview list",
            || model(false, false),
            Title(" services "),
        ),
        (
            "services overview tabs",
            || after(model(false, false), &[Enter]),
            Title(" grafana "),
        ),
        ("services logs tabs", || logs_model(false), Title(" loki ")),
        (
            "services logs list",
            || after(logs_model(false), &[Char('o'), Char('o')]),
            Title(" services "),
        ),
        (
            "sonda list",
            || after(sonda_model(), &[Esc]),
            Title(" services "),
        ),
        ("sonda tabs", sonda_model, At([(25, 6), (56, 6)])),
        (
            "sonda lines",
            || after(sonda_model(), &[Enter]),
            At([(45, 6), (80, 6)]),
        ),
        (
            "sonda without rows",
            || sonda_failed("refused"),
            At([(25, 6), (56, 6)]),
        ),
        (
            "sonda prompt",
            || after(sonda_model(), &[Char('n')]),
            At([(25, 6), (56, 6)]),
        ),
        ("sonda only stack", sonda_only_stack, At([(25, 6), (56, 6)])),
        ("devices list", devices_model, Title(" devices 2 ")),
        (
            "devices without a device",
            without_a_device,
            Title(" devices 0 "),
        ),
        ("devices overview tabs", || on_tab(0), Title(" srl1 ")),
        ("devices interfaces tabs", || on_tab(1), Title(" srl1 ")),
        ("devices timeline tabs", || on_tab(2), Title(" srl1 ")),
        ("devices logs tabs", || on_tab(3), Title(" srl1 ")),
        ("entry box", || after(on_tab(2), &[Enter]), Title(" alert ")),
        (
            "entry box, then back out twice",
            || after(on_tab(2), &[Enter, Esc, Esc]),
            Title(" devices 2 "),
        ),
        ("lab list", lab_model, Title(" chapters ")),
        ("lab tabs", || after(lab_model(), &[Tab]), Title(" nodes ")),
        (
            "lab lines",
            || after(lab_model(), &[Tab, Tab]),
            Title(" ch1 "),
        ),
        (
            "lab without a chapter",
            lab_without_a_chapter,
            At([(23, 2), (42, 2)]),
        ),
        ("keys box", || pressed('?'), Title(" keys ")),
        (
            "lab keys box",
            || after(lab_model(), &[Char('?')]),
            Title(" keys "),
        ),
        (
            "devices keys box",
            || after(devices_model(), &[Char('?')]),
            Title(" keys "),
        ),
        ("error row", || model(false, true), Title(" services ")),
        ("run pane opened by o", || pressed('o'), Title(" run ")),
        (
            "run pane folded",
            || ran(Some(End::Exited(0)), true),
            Title(" services "),
        ),
        (
            "run pane with the focus",
            || focused(ran(Some(End::Exited(0)), false), 100, 30),
            Title(" run "),
        ),
        ("lab run pane open", refused, Title(" chapters ")),
        (
            "lab run pane folded",
            || after(refused(), &[Esc]),
            Title(" chapters "),
        ),
        ("question", || pressed('u'), Title(" services ")),
        (
            "filter",
            || after(devices_model(), &[Char('/'), Char('s')]),
            Title(" devices 2 "),
        ),
    ];
    for (state, build, corner) in states {
        for (size, (width, height)) in SIZES.into_iter().enumerate() {
            let buffer = render(build(), width, height);
            let screen = lines(&buffer);
            let text = screen.join("\n");
            for symbol in ["╭", "╮", "╰", "╯"] {
                let count = focused_cells(&buffer, symbol).len();
                assert_eq!(count, 1, "{state} {width}x{height} {symbol}\n{text}");
            }
            let (x, y) = focused_cells(&buffer, "╭")[0];
            let (column, row) = (usize::from(x), usize::from(y));
            let after: String = screen[row].chars().skip(column + 1).collect();
            match corner {
                Title(title) => assert!(
                    after.starts_with(title),
                    "{state} {width}x{height} {title}\n{text}"
                ),
                At(places) => assert_eq!(
                    (column, row),
                    places[size],
                    "{state} {width}x{height}\n{text}"
                ),
            }
        }
    }
    for (width, height) in [(59, 15), (60, 14)] {
        let text = lines(&render(model(false, false), width, height)).join("\n");
        assert!(
            !text.contains(['╭', '╮', '╰', '╯']),
            "too small {width}x{height}\n{text}"
        );
    }
}
