use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use nobs_core::names::{Kind, Names};
use nobs_core::status::Service;
use nobs_tui::history::{Key, Series};
use nobs_tui::{Command, Update};

#[path = "../../tests/support/stub.rs"]
mod stub;
use stub::Stub;

#[allow(dead_code)]
mod pollers;
use pollers::start_named_pollers;

const MATRIX: &str = r#"{"status":"success","data":{"resultType":"matrix","result":[
    {"metric":{"host":"srl1"},"values":[[1793960370,"4"],[1793960400,"3"]]},
    {"metric":{"host":"srl2"},"values":[[1793960400,"0"]]}
]}}"#;
const LOG_MATRIX: &str = r#"{"status":"success","data":{"resultType":"matrix","result":[
    {"metric":{},"values":[[1793960400,"12"]]}
]}}"#;

type Answers = Vec<(Key, Vec<(i64, f64)>)>;

fn next_history(updates: &std::sync::mpsc::Receiver<Update>) -> Answers {
    let end = Instant::now() + Duration::from_secs(10);
    while let Ok(update) = updates.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let Update::History(answers) = update {
            return answers.unwrap();
        }
    }
    panic!("no history update");
}

fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            out.push(u8::from_str_radix(&text[at + 1..at + 3], 16).unwrap());
            at += 3;
        } else {
            out.push(if bytes[at] == b'+' { b' ' } else { bytes[at] });
            at += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn parameters(path: &str) -> BTreeMap<String, String> {
    let (_, query) = path.split_once('?').unwrap();
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_string(), decoded(value)))
        .collect()
}

fn sent(stub: &Stub, prefix: &str) -> Vec<BTreeMap<String, String>> {
    stub.requests()
        .iter()
        .filter(|request| request.path.starts_with(prefix))
        .map(|request| parameters(&request.path))
        .collect()
}

fn number(parameters: &BTreeMap<String, String>, name: &str) -> i64 {
    parameters[name].parse().unwrap()
}

#[test]
fn the_history_poller_asks_the_window_with_the_names_of_the_map_and_keys_each_device() {
    let stub = Stub::start(&[
        ("GET", "/api/v1/query_range*", 200, MATRIX),
        ("GET", "/loki/api/v1/query_range*", 200, LOG_MATRIX),
    ]);
    let mut names = Names {
        device: "host".to_string(),
        interface_state: "if_oper".to_string(),
        traffic_in: "in_bytes".to_string(),
        alerts: "FIRING_ALERTS".to_string(),
        ..Names::default()
    };
    names.bgp.metric = "bgp_state".to_string();
    let (pollers, updates) = start_named_pollers(&stub, names);
    pollers.send(Command::Ask(Service::Metrics, true));
    pollers.send(Command::Ask(Service::Logs, true));

    let first = loop {
        let answers = next_history(&updates);
        if answers
            .iter()
            .any(|(key, _)| *key == Key::Environment(Series::LogLines))
        {
            break answers;
        }
    };
    let asked_first = sent(&stub, "/api/v1/query_range");
    let logs_first = sent(&stub, "/loki/api/v1/query_range");
    pollers.send(Command::Window(60));
    next_history(&updates);
    pollers.send(Command::Quit);

    let device = |name: &str, series| Key::Device(name.to_string(), series);
    let points = |key: &Key| {
        first
            .iter()
            .find(|(held, _)| held == key)
            .map(|(_, points)| points.clone())
    };
    assert_eq!(
        points(&device("srl1", Series::InterfacesUp)),
        Some(vec![(1793960370, 4.0), (1793960400, 3.0)])
    );
    assert_eq!(
        points(&device("srl2", Series::InterfacesUp)),
        Some(vec![(1793960400, 0.0)])
    );
    assert_eq!(
        points(&device("srl2", Series::Good(Kind::Bgp))),
        Some(vec![(1793960400, 0.0)])
    );
    let seconds = |name: &str| number(&logs_first[0], name) / 1_000_000_000;
    let mut filled: Vec<(i64, f64)> = (seconds("start")..=seconds("end"))
        .step_by(30)
        .map(|at| (at, 0.0))
        .chain([(1793960400, 12.0)])
        .collect();
    filled.sort_by_key(|(at, _)| *at);
    assert_eq!(points(&Key::Environment(Series::LogLines)), Some(filled));
    assert_eq!(
        points(&Key::Environment(Series::TimeSeries)),
        Some(vec![
            (1793960370, 4.0),
            (1793960400, 3.0),
            (1793960400, 0.0)
        ])
    );

    let queries: Vec<&str> = asked_first
        .iter()
        .map(|sent| sent["query"].as_str())
        .collect();
    for expected in [
        "sum by (host) (if_oper == bool 1)",
        "sum by (host) (rate(in_bytes[60s])) * 8",
        "sum by (host) (rate(interface_out_octets[60s])) * 8",
        "sum by (host) (bgp_state == bool 1)",
        r#"count(FIRING_ALERTS{alertstate="firing"}) or vector(0)"#,
        r#"count({host=~".+"})"#,
    ] {
        assert!(queries.contains(&expected), "{expected}: {queries:?}");
    }
    for sent in &asked_first {
        assert_eq!(number(sent, "end") - number(sent, "start"), 30 * 60);
        assert_eq!(sent["step"], "30");
    }
    assert_eq!(
        logs_first[0]["query"],
        r#"sum(count_over_time({host=~".+", ai_rca!="true"}[30s]))"#
    );
    assert_eq!(
        number(&logs_first[0], "end") - number(&logs_first[0], "start"),
        30 * 60 * 1_000_000_000
    );

    let widened = sent(&stub, "/api/v1/query_range");
    let last = widened.last().unwrap();
    assert_eq!(number(last, "end") - number(last, "start"), 60 * 60);
    assert_eq!(last["step"], "60");
}
