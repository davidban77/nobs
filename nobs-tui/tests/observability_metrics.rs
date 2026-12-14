use std::cell::Cell;
use std::time::{Duration, Instant};

use nobs_core::lab::services;
use nobs_core::names::Names;
use nobs_core::status::Service;
use nobs_tui::{Command, Tab, Update, Workbench};

#[path = "../../tests/support/stub.rs"]
mod stub;
use stub::Stub;

mod pollers;
use pollers::{press, pump_until, send, shell, start_named_pollers, start_pollers};

const PROMETHEUS_BODY: &str = r#"{"status":"success","data":{"resultType":"vector","result":[
    {"metric":{"__name__":"bgp_oper_state","device":"srl1","peer_address":"10.1.2.2"},"value":[1793960400,"1"]}
]}}"#;
const QUICK: Duration = Duration::from_millis(500);

fn prometheus_listed() -> Update {
    Update::Services(
        0,
        Ok(vec!["prometheus".to_string()]),
        Ok(services(r#"{"Service":"prometheus","State":"running"}"#).unwrap()),
    )
}

fn queries(stub: &Stub) -> usize {
    stub.requests()
        .iter()
        .filter(|request| request.path.starts_with("/api/v1/query"))
        .count()
}

#[test]
fn opening_and_leaving_the_metrics_view_sends_no_new_request() {
    let stub = Stub::start(&[("GET", "/api/v1/query*", 200, PROMETHEUS_BODY)]);
    let (pollers, updates) = start_pollers(&stub);
    let mut model = shell(Workbench::Devices);
    send(&pollers, model.apply(prometheus_listed()));
    let seen = Cell::new((false, false));
    let metrics_and_history = |update: &Update| {
        let (metrics, history) = seen.get();
        let metrics = metrics || matches!(update, Update::Metrics(Ok(_)));
        let history = history || matches!(update, Update::History(_));
        seen.set((metrics, history));
        metrics && history
    };
    assert!(pump_until(
        &mut model,
        &pollers,
        &updates,
        Duration::from_secs(5),
        metrics_and_history
    ));
    let before = queries(&stub);

    let mut sent = Vec::new();
    for typed in "3[][".chars() {
        let commands = press(&mut model, typed);
        sent.extend(commands.clone());
        send(&pollers, commands);
    }
    pump_until(&mut model, &pollers, &updates, QUICK, |_| false);
    let after_the_keys = queries(&stub);
    send(&pollers, press(&mut model, 'r'));
    pump_until(&mut model, &pollers, &updates, QUICK, |_| false);
    let after_refresh = queries(&stub);
    pollers.send(Command::Quit);

    assert_eq!(model.tab(), Tab::Metrics);
    assert!(
        !sent
            .iter()
            .any(|command| matches!(command, Command::Ask(..))),
        "{sent:?}"
    );
    assert_eq!(after_the_keys, before);
    assert!(after_refresh > after_the_keys);
}

#[test]
fn the_metrics_poller_asks_the_version_once_and_again_only_after_a_failed_ask() {
    let stub = Stub::start(&[
        ("GET", "/api/v1/query*", 200, PROMETHEUS_BODY),
        ("GET", "/api/v1/status/buildinfo", 500, ""),
        (
            "GET",
            "/api/v1/status/buildinfo",
            200,
            r#"{"status":"success","data":{"version":"3.1.0"}}"#,
        ),
    ]);
    let (pollers, updates) = start_pollers(&stub);
    let mut model = shell(Workbench::Devices);
    send(&pollers, model.apply(prometheus_listed()));
    let versions = Cell::new(0);
    for _ in 0..4 {
        let metrics = |update: &Update| {
            if matches!(update, Update::Version(Service::Metrics, _)) {
                versions.set(versions.get() + 1);
            }
            matches!(update, Update::Metrics(Ok(_)))
        };
        assert!(pump_until(
            &mut model,
            &pollers,
            &updates,
            Duration::from_secs(5),
            metrics
        ));
        pollers.send(Command::Refresh);
    }
    pollers.send(Command::Quit);

    let asked = stub
        .requests()
        .iter()
        .filter(|request| request.path == "/api/v1/status/buildinfo")
        .count();
    assert_eq!(asked, 2);
    assert_eq!(versions.get(), 1);
    assert_eq!(model.version(Service::Metrics), Some("3.1.0"));
}

#[test]
fn the_metrics_query_names_the_metrics_of_the_map() {
    let stub = Stub::start(&[("GET", "/api/v1/query*", 200, PROMETHEUS_BODY)]);
    let mut names = Names::default();
    names.bgp.metric = "bgp_state".to_string();
    names.interface_state = "if_oper".to_string();
    let (pollers, updates) = start_named_pollers(&stub, names);
    pollers.send(Command::Ask(Service::Metrics, true));

    let end = Instant::now() + Duration::from_secs(5);
    let answered = std::iter::from_fn(|| {
        updates
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .ok()
    })
    .any(|update| matches!(update, Update::Metrics(Ok(_))));
    pollers.send(Command::Quit);

    assert!(answered);
    let paths: Vec<String> = stub
        .requests()
        .into_iter()
        .map(|request| request.path)
        .filter(|path| !path.starts_with("/api/v1/query_range"))
        .collect();
    assert_eq!(
        paths.first().map(String::as_str),
        Some("/api/v1/query?query=%7B__name__%3D~%22bgp_state%7Cinterface_admin_state%7Cif_oper%22%7D"),
        "{paths:?}"
    );
}
