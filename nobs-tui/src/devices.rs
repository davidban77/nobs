use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nobs_core::alertmanager::Alert;
use nobs_core::lab::{self, Platform};
use nobs_core::loki::Line;
use nobs_core::names::{self, Names};
use nobs_core::prefect::FlowRun;
use nobs_core::prometheus::Sample;
use nobs_core::sot::{Device, Interface, Session};
use nobs_core::{evidence, time};

const DASH: &str = "—";
const UNKNOWN: &str = "?";
const NANOSECONDS_PER_SECOND: i64 = 1_000_000_000;
const SECONDS_PER_DAY: i64 = 86_400;
const INSTANCE: &str = "default";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Ok,
    Warn,
    Down,
    Unknown,
    NoSessions,
}

impl Health {
    pub fn text(self) -> &'static str {
        match self {
            Health::Ok => "ok",
            Health::Warn => "degraded",
            Health::Down => "down",
            Health::Unknown => "unknown",
            Health::NoSessions => DASH,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListRow {
    pub name: String,
    pub kind: String,
    pub health: Health,
    pub alerts: Option<(usize, bool)>,
    pub maintenance: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub name: String,
    pub intent: String,
    pub admin: String,
    pub oper: String,
    pub peer: String,
    pub bgp: String,
    pub differs: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MetricsRow {
    pub name: String,
    pub health: Health,
    pub interfaces: Option<(usize, usize)>,
    pub sessions: Option<(usize, usize)>,
    pub no_data: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Alert,
    Flow,
    Rca,
    Log,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Alert => "alert",
            Kind::Flow => "flow",
            Kind::Rca => "rca",
            Kind::Log => "log",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub nanoseconds: i64,
    pub kind: Kind,
    pub text: String,
}

fn label<'a>(sample: &'a Sample, name: &str) -> Option<&'a str> {
    sample.labels.get(name).map(String::as_str)
}

fn value_of(
    names: &Names,
    samples: &[Sample],
    metric: &str,
    device: &str,
    wanted: &str,
) -> Option<f64> {
    samples
        .iter()
        .find(|sample| {
            label(sample, "__name__") == Some(metric)
                && label(sample, &names.device) == Some(device)
                && label(sample, &names.interface) == Some(wanted)
        })
        .map(|sample| sample.value)
}

pub fn oper_states(
    names: &Names,
    device: &str,
    sessions: &[Session],
    samples: &[Sample],
) -> BTreeMap<String, f64> {
    let bgp = &names.bgp;
    sessions
        .iter()
        .filter_map(|session| {
            let value = samples
                .iter()
                .find(|sample| {
                    label(sample, "__name__") == Some(bgp.metric.as_str())
                        && label(sample, &names.device) == Some(device)
                        && label(sample, &bgp.peer) == Some(session.peer.as_str())
                        && session
                            .afi_safi
                            .as_deref()
                            .is_none_or(|family| label(sample, &bgp.family) == Some(family))
                        && label(sample, &bgp.instance) == Some(INSTANCE)
                })
                .map(|sample| sample.value)?;
            Some((session.peer.clone(), value))
        })
        .collect()
}

pub fn session_states(
    names: &Names,
    device: &Device,
    samples: Option<&[Sample]>,
) -> Vec<(Session, String)> {
    let values = samples.map(|samples| oper_states(names, &device.name, &device.sessions, samples));
    device
        .sessions
        .iter()
        .map(|session| {
            let state = match &values {
                Some(values) => session_word(names, values.get(&session.peer).copied()),
                None => UNKNOWN.to_string(),
            };
            (session.clone(), state)
        })
        .collect()
}

fn session_word(names: &Names, value: Option<f64>) -> String {
    match value {
        Some(value) if value == names.bgp.good => "up".to_string(),
        Some(_) if names.bgp.good != Names::default().bgp.good => "not up".to_string(),
        value => evidence::decode_oper(value),
    }
}

pub fn session_read(state: &str) -> bool {
    !matches!(state, UNKNOWN | DASH)
}

pub fn session_counts(states: &[(Session, String)]) -> (usize, usize, usize) {
    let up = states.iter().filter(|(_, state)| state == "up").count();
    let read = states
        .iter()
        .filter(|(_, state)| session_read(state))
        .count();
    (up, read - up, states.len() - read)
}

pub fn sessions_up(states: &[(Session, String)]) -> (usize, usize) {
    let (up, _, unread) = session_counts(states);
    if unread == states.len() {
        (0, 0)
    } else {
        (up, states.len())
    }
}

pub fn metrics_row(
    names: &Names,
    device: &Device,
    samples: Option<&[Sample]>,
    found: &[names::Kind],
) -> MetricsRow {
    let name = device.name.clone();
    let health = device_health(names, device, samples, found);
    let Some(samples) = samples else {
        return MetricsRow {
            name,
            health,
            interfaces: None,
            sessions: None,
            no_data: false,
        };
    };
    if !any_series(names, &device.name, samples) {
        return MetricsRow {
            name,
            health,
            interfaces: None,
            sessions: None,
            no_data: true,
        };
    }
    let interfaces = interfaces_up(&join(
        names,
        &device.name,
        &device.interfaces,
        &device.sessions,
        Some(samples),
    ));
    let sessions = if found.contains(&names::Kind::Bgp) {
        sessions_up(&session_states(names, device, Some(samples)))
    } else {
        (0, 0)
    };
    MetricsRow {
        name,
        health,
        interfaces: Some(interfaces),
        sessions: Some(sessions),
        no_data: false,
    }
}

fn interfaces_up(rows: &[Row]) -> (usize, usize) {
    let wanted: Vec<&Row> = rows
        .iter()
        .filter(|row| row.intent == "up" && row.oper != DASH)
        .collect();
    let up = wanted.iter().filter(|row| row.oper == "up").count();
    (up, wanted.len())
}

pub fn any_series(names: &Names, device: &str, samples: &[Sample]) -> bool {
    samples
        .iter()
        .any(|sample| label(sample, &names.device) == Some(device))
}

pub fn health(
    names: &Names,
    sessions: &[Session],
    values: Option<&BTreeMap<String, f64>>,
    any_series: bool,
) -> Health {
    if sessions.is_empty() {
        return Health::NoSessions;
    }
    let Some(values) = values else {
        return Health::Unknown;
    };
    if values.is_empty() && !any_series {
        Health::Down
    } else if sessions
        .iter()
        .all(|session| values.get(&session.peer) == Some(&names.bgp.good))
    {
        Health::Ok
    } else {
        Health::Warn
    }
}

fn interface_health(names: &Names, device: &Device, samples: Option<&[Sample]>) -> Health {
    let rows = join(
        names,
        &device.name,
        &device.interfaces,
        &device.sessions,
        samples,
    );
    if !rows.iter().any(|row| row.intent == "up") {
        return Health::NoSessions;
    }
    if samples.is_none() {
        return Health::Unknown;
    }
    match interfaces_up(&rows) {
        (_, 0) => Health::Down,
        (up, wanted) if up == wanted => Health::Ok,
        _ => Health::Warn,
    }
}

pub fn kind_short(kind: Option<&str>) -> String {
    match kind {
        None => DASH.to_string(),
        Some(kind) => match lab::platform(kind) {
            Some(Platform::SrLinux) => "srl".to_string(),
            Some(Platform::Ceos) => "ceos".to_string(),
            None => kind.to_string(),
        },
    }
}

pub fn list_rows(
    names: &Names,
    devices: &[Device],
    samples: Option<&[Sample]>,
    found: &[names::Kind],
    alerts: Option<&[Alert]>,
) -> Vec<ListRow> {
    devices
        .iter()
        .map(|device| ListRow {
            name: device.name.clone(),
            kind: kind_short(device.kind.as_deref()),
            health: device_health(names, device, samples, found),
            alerts: alerts.map(|alerts| alert_count(names, alerts, &device.name)),
            maintenance: device.maintenance,
        })
        .collect()
}

fn device_health(
    names: &Names,
    device: &Device,
    samples: Option<&[Sample]>,
    found: &[names::Kind],
) -> Health {
    if found.contains(&names::Kind::Bgp) {
        health(
            names,
            &device.sessions,
            samples
                .map(|samples| oper_states(names, &device.name, &device.sessions, samples))
                .as_ref(),
            samples.is_some_and(|samples| {
                names::found(names, samples, Some(&[&device.name])).contains(&names::Kind::Bgp)
            }),
        )
    } else {
        interface_health(names, device, samples)
    }
}

pub fn alert_device<'a>(names: &Names, alert: &'a Alert) -> Option<&'a str> {
    alert.labels.get(&names.device).map(String::as_str)
}

pub fn alert_count(names: &Names, alerts: &[Alert], device: &str) -> (usize, bool) {
    let counted: Vec<&Alert> = alerts
        .iter()
        .filter(|alert| {
            alert_device(names, alert) == Some(device) && alert.state_word() == "firing"
        })
        .collect();
    let critical = counted
        .iter()
        .any(|alert| alert.labels.get("severity").map(String::as_str) == Some("critical"));
    (counted.len(), critical)
}

pub fn join(
    names: &Names,
    device: &str,
    interfaces: &[Interface],
    sessions: &[Session],
    samples: Option<&[Sample]>,
) -> Vec<Row> {
    let states = samples.map(|samples| oper_states(names, device, sessions, samples));
    interfaces
        .iter()
        .map(|interface| {
            let session = interface.address.as_deref().and_then(|address| {
                sessions
                    .iter()
                    .find(|session| contains(address, &session.peer))
            });
            let live = |metric: &str| match samples {
                None => UNKNOWN.to_string(),
                Some(samples) => value_of(names, samples, metric, device, &interface.name)
                    .map_or(DASH.to_string(), |value| interface_word(names, value)),
            };
            let admin = live(&names.interface_admin);
            let oper = live(&names.interface_state);
            let bgp = match (session, &states) {
                (None, _) => String::new(),
                (Some(_), None) => UNKNOWN.to_string(),
                (Some(session), Some(states)) => states
                    .get(&session.peer)
                    .map_or(DASH.to_string(), |value| session_word(names, Some(*value))),
            };
            let differs = (session_read(&bgp) && !matches!(bgp.as_str(), "up" | ""))
                || (admin == "up" && oper == "down");
            Row {
                name: interface.name.clone(),
                intent: interface
                    .expected_state
                    .clone()
                    .unwrap_or_else(|| DASH.to_string()),
                admin,
                oper,
                peer: session.map_or(String::new(), |session| session.peer.clone()),
                bgp,
                differs,
            }
        })
        .collect()
}

fn interface_word(names: &Names, value: f64) -> String {
    if value == names.interface_up {
        "up".to_string()
    } else if value == 2.0 {
        "down".to_string()
    } else {
        "unknown".to_string()
    }
}

fn contains(subnet: &str, address: &str) -> bool {
    let Some((network, length)) = subnet.split_once('/') else {
        return false;
    };
    let (Ok(network), Ok(length), Ok(address)) = (
        network.parse::<Ipv4Addr>(),
        length.parse::<u32>(),
        address.parse::<Ipv4Addr>(),
    ) else {
        return false;
    };
    if length > 32 {
        return false;
    }
    let mask = u32::MAX.checked_shl(32 - length).unwrap_or(0);
    u32::from(network) & mask == u32::from(address) & mask
}

pub fn merge(
    device: &str,
    alerts: &[&Alert],
    runs: &[FlowRun],
    rcas: &[Line],
    logs: &[(i64, &str)],
    window: Duration,
    now: SystemTime,
) -> Vec<Entry> {
    let alerts = alerts.iter().filter_map(|alert| {
        let mut text = format!(
            "{}  {}",
            alert.labels.get("alertname").map_or(DASH, String::as_str),
            alert.state_word()
        );
        for (name, value) in &alert.labels {
            text.push_str(&format!("\n{name}={value}"));
        }
        Some(Entry {
            nanoseconds: nanoseconds_of(&alert.starts_at)?,
            kind: Kind::Alert,
            text,
        })
    });
    let flows = runs
        .iter()
        .filter(|run| run.device.as_deref() == Some(device))
        .filter_map(|run| {
            Some(Entry {
                nanoseconds: nanoseconds_of(&run.start_time)?,
                kind: Kind::Flow,
                text: format!("{}  {}", run.name, run.state),
            })
        });
    let rcas = rcas.iter().filter_map(|line| {
        Some(Entry {
            nanoseconds: line.nanoseconds,
            kind: Kind::Rca,
            text: evidence::rca_record(&line.text)?.message,
        })
    });
    let logs = logs.iter().map(|(nanoseconds, text)| Entry {
        nanoseconds: *nanoseconds,
        kind: Kind::Log,
        text: text.to_string(),
    });
    let oldest = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_nanos()).unwrap_or(i64::MAX)
        })
        .saturating_sub(i64::try_from(window.as_nanos()).unwrap_or(i64::MAX));
    let mut entries: Vec<Entry> = alerts
        .chain(flows)
        .chain(rcas)
        .chain(logs)
        .filter(|entry| entry.nanoseconds >= oldest)
        .collect();
    entries.sort_by_key(|entry| Reverse(entry.nanoseconds));
    entries
}

fn nanoseconds_of(text: &str) -> Option<i64> {
    time::parse_rfc3339(text)?.checked_mul(NANOSECONDS_PER_SECOND)
}

pub fn counts(entries: &[Entry]) -> [usize; 4] {
    let count = |kind| entries.iter().filter(|entry| entry.kind == kind).count();
    [
        count(Kind::Alert),
        count(Kind::Flow),
        count(Kind::Rca),
        count(Kind::Log),
    ]
}

pub fn window_text(minutes: u64) -> String {
    if minutes >= 60 && minutes.is_multiple_of(60) {
        format!("{}h", minutes / 60)
    } else {
        format!("{minutes}m")
    }
}

pub fn clock_of(nanoseconds: i64) -> String {
    let of_day = nanoseconds
        .div_euclid(NANOSECONDS_PER_SECOND)
        .rem_euclid(SECONDS_PER_DAY);
    format!(
        "{:02}:{:02}:{:02}",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

#[cfg(test)]
mod tests {
    use nobs_core::names::Bgp;

    use super::*;

    const DEVICE: &str = "nobs-t-srl1";

    fn interface(name: &str, expected_state: Option<&str>) -> Interface {
        Interface {
            name: name.to_string(),
            role: None,
            address: None,
            expected_state: expected_state.map(str::to_string),
        }
    }

    fn session(peer: &str) -> Session {
        Session {
            peer: peer.to_string(),
            afi_safi: None,
            expected_state: None,
            remote_as: None,
            expected_prefixes: None,
            reason: None,
        }
    }

    fn device(interfaces: Vec<Interface>, sessions: Vec<Session>) -> Device {
        Device {
            name: DEVICE.to_string(),
            kind: None,
            site: None,
            role: None,
            asn: None,
            maintenance: false,
            interfaces,
            sessions,
        }
    }

    fn sample(pairs: &[(&str, &str)], value: f64) -> Sample {
        Sample {
            labels: pairs
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            value,
        }
    }

    fn oper(device: &str, name: &str, value: f64) -> Sample {
        sample(
            &[
                ("__name__", "interface_oper_state"),
                ("device", device),
                ("name", name),
            ],
            value,
        )
    }

    fn peer(address: &str, value: f64) -> Sample {
        sample(
            &[
                ("__name__", "bgp_oper_state"),
                ("device", DEVICE),
                ("peer_address", address),
                ("afi_safi_name", "ipv4-unicast"),
                ("name", "default"),
            ],
            value,
        )
    }

    fn row_of(interfaces: Vec<Interface>, samples: &[Sample]) -> MetricsRow {
        metrics_row(
            &Names::default(),
            &device(interfaces, Vec::new()),
            Some(samples),
            &[names::Kind::Bgp],
        )
    }

    #[test]
    fn an_interface_wanted_up_and_up_counts_up() {
        let row = row_of(
            vec![interface("ethernet-1/1", Some("up"))],
            &[oper(DEVICE, "ethernet-1/1", 1.0)],
        );

        assert_eq!(row.interfaces, Some((1, 1)));
    }

    #[test]
    fn an_interface_wanted_up_and_down_counts_wanted_not_up() {
        let row = row_of(
            vec![interface("ethernet-1/1", Some("up"))],
            &[oper(DEVICE, "ethernet-1/1", 2.0)],
        );

        assert_eq!(row.interfaces, Some((0, 1)));
    }

    #[test]
    fn an_interface_wanted_up_and_not_reported_is_not_counted() {
        let row = row_of(
            vec![
                interface("ethernet-1/1", Some("up")),
                interface("lo0", Some("up")),
            ],
            &[oper(DEVICE, "ethernet-1/1", 1.0)],
        );

        assert_eq!(row.interfaces, Some((1, 1)));
    }

    #[test]
    fn an_interface_wanted_down_is_not_counted() {
        let row = row_of(
            vec![interface("ethernet-1/1", Some("down"))],
            &[oper(DEVICE, "ethernet-1/1", 2.0)],
        );

        assert_eq!(row.interfaces, Some((0, 0)));
    }

    #[test]
    fn an_interface_without_intent_is_not_counted() {
        let row = row_of(
            vec![interface("ethernet-1/1", None)],
            &[oper(DEVICE, "ethernet-1/1", 2.0)],
        );

        assert_eq!(row.interfaces, Some((0, 0)));
    }

    #[test]
    fn a_device_without_interfaces_shows_a_dash() {
        let row = row_of(Vec::new(), &[peer("10.1.2.2", 1.0)]);

        assert_eq!(row.interfaces, Some((0, 0)));
        assert!(!row.no_data, "{row:?}");
    }

    #[test]
    fn an_unknown_state_counts_wanted_not_up() {
        let row = row_of(
            vec![interface("ethernet-1/1", Some("up"))],
            &[oper(DEVICE, "ethernet-1/1", 7.0)],
        );

        assert_eq!(row.interfaces, Some((0, 1)));
    }

    #[test]
    fn wanted_interfaces_none_reported_show_a_dash() {
        let row = row_of(
            vec![
                interface("ethernet-1/1", Some("up")),
                interface("lo0", Some("up")),
            ],
            &[peer("10.1.2.2", 1.0)],
        );

        assert_eq!(row.interfaces, Some((0, 0)));
        assert!(!row.no_data, "{row:?}");
    }

    #[test]
    fn the_session_words_and_their_count_are_up_of_every_intended_session() {
        let device = device(
            Vec::new(),
            vec![
                session("10.1.2.2"),
                session("10.1.7.2"),
                session("10.1.99.2"),
            ],
        );
        let samples = [peer("10.1.2.2", 1.0), peer("10.1.7.2", 3.0)];

        let states = session_states(&Names::default(), &device, Some(&samples));
        let unanswered = session_states(&Names::default(), &device, None);

        let words: Vec<&str> = states.iter().map(|(_, state)| state.as_str()).collect();
        assert_eq!(words, ["up", "idle", "—"]);
        assert_eq!(sessions_up(&states), (1, 3));
        let words: Vec<&str> = unanswered.iter().map(|(_, state)| state.as_str()).collect();
        assert_eq!(words, ["?", "?", "?"]);
    }

    #[test]
    fn the_session_counts_are_up_read_and_not_up_and_not_read() {
        let counts = |words: &[&str]| {
            let states: Vec<(Session, String)> = words
                .iter()
                .map(|word| (session("10.1.2.2"), word.to_string()))
                .collect();
            session_counts(&states)
        };

        assert_eq!(counts(&["?", "?", "?"]), (0, 0, 3));
        assert_eq!(counts(&["—", "—", "—"]), (0, 0, 3));
        assert_eq!(counts(&["—", "up", "up"]), (2, 0, 1));
        assert_eq!(counts(&["—", "idle", "up"]), (1, 1, 1));
        assert_eq!(counts(&["unknown", "not up", "up"]), (1, 2, 0));
    }

    #[test]
    fn a_session_word_follows_the_good_value_of_the_map() {
        let device = device(Vec::new(), vec![session("10.1.2.2"), session("10.1.7.2")]);
        let samples = [peer("10.1.2.2", 6.0), peer("10.1.7.2", 1.0)];
        let names = Names {
            bgp: names::Bgp {
                good: 6.0,
                ..names::Bgp::default()
            },
            ..Names::default()
        };

        let states = session_states(&names, &device, Some(&samples));

        let words: Vec<&str> = states.iter().map(|(_, state)| state.as_str()).collect();
        assert_eq!(words, ["up", "not up"]);
    }

    #[test]
    fn the_bgp_cell_of_an_interface_follows_the_good_value_of_the_map() {
        let addressed = |name: &str, address: &str| Interface {
            address: Some(address.to_string()),
            ..interface(name, None)
        };
        let interfaces = [
            addressed("ethernet-1/1", "10.1.2.1/30"),
            addressed("ethernet-1/2", "10.1.7.1/30"),
        ];
        let sessions = [session("10.1.2.2"), session("10.1.7.2")];
        let samples = [peer("10.1.2.2", 6.0), peer("10.1.7.2", 1.0)];
        let names = Names {
            bgp: names::Bgp {
                good: 6.0,
                ..names::Bgp::default()
            },
            ..Names::default()
        };

        let rows = join(&names, DEVICE, &interfaces, &sessions, Some(&samples));

        let words: Vec<&str> = rows.iter().map(|row| row.bgp.as_str()).collect();
        assert_eq!(words, ["up", "not up"]);
    }

    #[test]
    fn the_bgp_cell_of_a_row_counts_the_established_of_the_intended_sessions() {
        let device = device(
            Vec::new(),
            vec![
                session("10.1.2.2"),
                session("10.1.7.2"),
                session("10.1.99.2"),
            ],
        );
        let samples = [peer("10.1.2.2", 1.0), peer("10.1.7.2", 3.0)];

        let row = metrics_row(
            &Names::default(),
            &device,
            Some(&samples),
            &[names::Kind::Bgp],
        );
        let without_bgp = metrics_row(&Names::default(), &device, Some(&samples), &[]);

        assert_eq!(row.sessions, Some((1, 3)));
        assert_eq!(without_bgp.sessions, Some((0, 0)));
    }

    #[test]
    fn a_device_without_values_says_no_data() {
        let row = row_of(
            vec![interface("ethernet-1/1", Some("up"))],
            &[oper("nobs-t-srl2", "ethernet-1/1", 1.0)],
        );

        assert_eq!((row.interfaces, row.sessions), (None, None));
        assert!(row.no_data, "{row:?}");
    }

    #[test]
    fn a_row_without_an_answer_shows_a_question_mark_in_both_cells() {
        let row = metrics_row(
            &Names::default(),
            &device(
                vec![interface("ethernet-1/1", Some("up"))],
                vec![session("10.1.2.2")],
            ),
            None,
            &[names::Kind::Bgp],
        );

        assert_eq!((row.interfaces, row.sessions), (None, None));
        assert!(!row.no_data, "{row:?}");
    }

    #[test]
    fn the_row_reads_the_metrics_and_labels_named_in_the_map() {
        let names = Names {
            device: "host".to_string(),
            interface: "ifname".to_string(),
            interface_state: "if_oper".to_string(),
            interface_up: 7.0,
            bgp: Bgp {
                metric: "bgp_state".to_string(),
                peer: "neighbor".to_string(),
                good: 6.0,
                ..Bgp::default()
            },
            ..Names::default()
        };
        let device = device(
            vec![interface("ethernet-1/1", Some("up"))],
            vec![session("10.1.2.2")],
        );
        let samples = [
            sample(
                &[
                    ("__name__", "if_oper"),
                    ("host", DEVICE),
                    ("ifname", "ethernet-1/1"),
                ],
                7.0,
            ),
            sample(
                &[
                    ("__name__", "bgp_state"),
                    ("host", DEVICE),
                    ("neighbor", "10.1.2.2"),
                    ("name", "default"),
                ],
                6.0,
            ),
        ];

        let found = [names::Kind::Bgp];
        let renamed = metrics_row(&names, &device, Some(&samples), &found);
        let workshop = metrics_row(&Names::default(), &device, Some(&samples), &found);
        let health = list_rows(
            &names,
            std::slice::from_ref(&device),
            Some(&samples),
            &found,
            None,
        )[0]
        .health;

        assert_eq!(renamed.interfaces, Some((1, 1)));
        assert!(!renamed.no_data, "{renamed:?}");
        assert_eq!(health, Health::Ok);
        assert!(workshop.no_data, "{workshop:?}");
    }

    #[test]
    fn without_a_found_kind_the_health_comes_from_the_interfaces_wanted_up() {
        let wanted = vec![
            interface("ethernet-1/1", Some("up")),
            interface("ethernet-1/2", Some("up")),
            interface("ethernet-1/3", Some("down")),
        ];
        let health = |interfaces: Vec<Interface>, samples: Option<&[Sample]>| {
            let device = device(interfaces, vec![session("10.1.2.2")]);
            list_rows(&Names::default(), &[device], samples, &[], None)[0].health
        };
        let both_up = [
            oper(DEVICE, "ethernet-1/1", 1.0),
            oper(DEVICE, "ethernet-1/2", 1.0),
            oper(DEVICE, "ethernet-1/3", 2.0),
        ];
        let one_down = [
            oper(DEVICE, "ethernet-1/1", 1.0),
            oper(DEVICE, "ethernet-1/2", 2.0),
        ];
        let other_device = [oper("nobs-t-srl2", "ethernet-1/1", 1.0)];

        assert_eq!(health(wanted.clone(), Some(&both_up)), Health::Ok);
        assert_eq!(health(wanted.clone(), Some(&one_down)), Health::Warn);
        assert_eq!(health(wanted.clone(), Some(&other_device)), Health::Down);
        assert_eq!(health(wanted, None), Health::Unknown);
        assert_eq!(
            health(
                vec![interface("ethernet-1/3", Some("down"))],
                Some(&both_up)
            ),
            Health::NoSessions
        );
    }

    #[test]
    fn a_session_without_a_family_matches_a_sample_of_any_family() {
        let samples = [sample(
            &[
                ("__name__", "bgp_oper_state"),
                ("device", DEVICE),
                ("peer_address", "10.1.2.2"),
                ("afi_safi_name", "ipv6-unicast"),
                ("name", "default"),
            ],
            1.0,
        )];

        let states = oper_states(&Names::default(), DEVICE, &[session("10.1.2.2")], &samples);

        assert_eq!(states.get("10.1.2.2"), Some(&1.0));
    }
}
