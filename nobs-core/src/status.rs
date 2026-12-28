use std::time::Duration;

use crate::http;
use crate::infrahub::host_address;
use crate::sonda::Sonda;

pub const TIMEOUT: Duration = Duration::from_secs(3);

type Place<'a> = &'a dyn Fn(&str) -> Option<String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Metrics,
    Logs,
    Alerts,
    Flows,
    Sot,
    Sonda,
    Grafana,
}

#[derive(Debug, Clone, Copy)]
pub struct Row {
    pub service: Service,
    pub word: &'static str,
    pub tool: &'static str,
    pub compose: &'static str,
    pub setting: Option<&'static str>,
    pub old_setting: Option<&'static str>,
    pub default: &'static str,
    pub health: &'static str,
}

impl Row {
    pub fn label(&self) -> String {
        if self.word.eq_ignore_ascii_case(self.tool) {
            self.word.to_string()
        } else {
            format!("{} ({})", self.word, self.tool)
        }
    }
}

pub const SERVICES: [Row; 7] = [
    Row {
        service: Service::Grafana,
        word: "grafana",
        tool: "Grafana",
        compose: "grafana",
        setting: None,
        old_setting: None,
        default: "http://localhost:3000",
        health: "/api/health",
    },
    Row {
        service: Service::Metrics,
        word: "metrics",
        tool: "Prometheus",
        compose: "prometheus",
        setting: Some("METRICS_URL"),
        old_setting: Some("PROMETHEUS_URL"),
        default: "http://localhost:9090",
        health: "/-/ready",
    },
    Row {
        service: Service::Logs,
        word: "logs",
        tool: "Loki",
        compose: "loki",
        setting: Some("LOGS_URL"),
        old_setting: Some("LOKI_URL"),
        default: "http://localhost:3001",
        health: "/ready",
    },
    Row {
        service: Service::Alerts,
        word: "alerts",
        tool: "Alertmanager",
        compose: "alertmanager",
        setting: Some("ALERTS_URL"),
        old_setting: Some("ALERTMANAGER_URL"),
        default: "http://localhost:9093",
        health: "/-/ready",
    },
    Row {
        service: Service::Sot,
        word: "sot",
        tool: "Infrahub",
        compose: "infrahub-server",
        setting: Some("INFRAHUB_ADDRESS"),
        old_setting: None,
        default: "http://localhost:8000",
        health: "/health",
    },
    Row {
        service: Service::Flows,
        word: "flows",
        tool: "Prefect",
        compose: "prefect-server",
        setting: Some("PREFECT_API_URL"),
        old_setting: None,
        default: "http://localhost:4200",
        health: "/api/health",
    },
    Row {
        service: Service::Sonda,
        word: "sonda",
        tool: "Sonda",
        compose: "sonda-server",
        setting: Some("SONDA_SERVER_URL"),
        old_setting: None,
        default: "http://localhost:8085",
        health: "/health",
    },
];

pub const fn row(service: Service) -> Row {
    let mut index = 0;
    while index < SERVICES.len() {
        if SERVICES[index].service as u8 == service as u8 {
            return SERVICES[index];
        }
        index += 1;
    }
    panic!("SERVICES lists every service")
}

pub(crate) fn service_named(name: &str) -> Option<Service> {
    SERVICES
        .iter()
        .find(|row| row.setting == Some(name) || row.old_setting == Some(name))
        .map(|row| row.service)
}

pub fn given(service: Service, flags: &[Option<&str>], places: &[Place<'_>]) -> Option<String> {
    let row = row(service);
    let names = [row.setting, row.old_setting];
    flags
        .iter()
        .map(|flag| flag.map(str::to_string))
        .chain(
            places
                .iter()
                .flat_map(|place| names.iter().flatten().map(move |name| place(name))),
        )
        .flatten()
        .find(|value| !value.trim().is_empty())
}

pub fn address(service: Service, flags: &[Option<&str>], places: &[Place<'_>]) -> String {
    given(service, flags, places).unwrap_or_else(|| row(service).default.to_string())
}

pub fn without_login(address: &str) -> String {
    let start = ["http://", "https://", "//"]
        .iter()
        .find(|scheme| {
            address
                .get(..scheme.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        })
        .map_or(0, |scheme| scheme.len());
    let (scheme, rest) = address.split_at(start);
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest.rsplit_once('@') {
        Some((login, shown)) if login.contains(':') || rest[..host_end].contains('@') => {
            format!("{scheme}{shown}")
        }
        _ => address.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Urls {
    pub grafana: String,
    pub prometheus: String,
    pub loki: String,
    pub alertmanager: String,
    pub infrahub: String,
    pub prefect: String,
    pub sonda: String,
    pub set: Vec<Service>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub service: Service,
    pub base: String,
    pub path: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Ok,
    Http(u16),
    Down(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub target: Target,
    pub state: State,
}

impl Urls {
    pub fn defaults() -> Self {
        Self::from_lookup(&[])
    }

    pub fn from_lookup(places: &[Place<'_>]) -> Self {
        let given: Vec<(Service, String)> = SERVICES
            .iter()
            .filter_map(|row| given(row.service, &[], places).map(|value| (row.service, value)))
            .collect();
        let address = |service: Service| {
            given
                .iter()
                .find(|(set, _)| *set == service)
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| row(service).default.to_string())
        };
        Self {
            grafana: address(Service::Grafana),
            prometheus: address(Service::Metrics),
            loki: address(Service::Logs),
            alertmanager: address(Service::Alerts),
            infrahub: address(Service::Sot),
            prefect: address(Service::Flows),
            sonda: address(Service::Sonda),
            set: given.iter().map(|(service, _)| *service).collect(),
        }
    }

    pub fn is_set(&self, service: Service) -> bool {
        self.set.contains(&service)
    }

    fn address(&self, service: Service) -> &str {
        match service {
            Service::Grafana => &self.grafana,
            Service::Metrics => &self.prometheus,
            Service::Logs => &self.loki,
            Service::Alerts => &self.alertmanager,
            Service::Sot => &self.infrahub,
            Service::Flows => &self.prefect,
            Service::Sonda => &self.sonda,
        }
    }
}

pub fn targets(urls: &Urls) -> Vec<Target> {
    SERVICES
        .iter()
        .map(|row| {
            let base = match row.service {
                Service::Sot => host_address(&urls.infrahub),
                Service::Flows => {
                    let prefect = urls.prefect.trim_end_matches('/');
                    prefect.strip_suffix("/api").unwrap_or(prefect).to_string()
                }
                service => urls.address(service).to_string(),
            };
            Target {
                service: row.service,
                base: base.trim_end_matches('/').to_string(),
                path: row.health,
            }
        })
        .collect()
}

pub fn probe(target: &Target) -> Probe {
    let (url, result) = if target.service == Service::Sonda {
        let result = Sonda::new(&target.base)
            .timeout(TIMEOUT)
            .health()
            .map(|reply| reply.status);
        (target.base.clone(), result)
    } else {
        let url = format!("{}{}", target.base, target.path);
        let result = http::get(&url, TIMEOUT).map(|reply| reply.status);
        (url, result)
    };
    let state = match result {
        Ok(status) if status < 400 => State::Ok,
        Ok(status) => State::Http(status),
        Err(error) => State::Down(http::reason(error, &url)),
    };
    Probe {
        target: target.clone(),
        state,
    }
}

pub fn probe_all(urls: &Urls) -> Vec<Probe> {
    targets(urls).iter().map(probe).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::http::stub::{Stub, CLOSED_URL};

    fn target(service: Service, base: &str, path: &'static str) -> Target {
        Target {
            service,
            base: base.to_string(),
            path,
        }
    }

    fn closed_port_url() -> String {
        CLOSED_URL.to_string()
    }

    fn urls_all_at(base: &str) -> Urls {
        Urls {
            grafana: base.to_string(),
            prometheus: base.to_string(),
            loki: base.to_string(),
            alertmanager: base.to_string(),
            infrahub: base.to_string(),
            prefect: base.to_string(),
            sonda: base.to_string(),
            set: Vec::new(),
        }
    }

    #[test]
    fn the_default_urls_are_the_environment_addresses() {
        assert_eq!(
            Urls::defaults(),
            Urls {
                grafana: "http://localhost:3000".to_string(),
                prometheus: "http://localhost:9090".to_string(),
                loki: "http://localhost:3001".to_string(),
                alertmanager: "http://localhost:9093".to_string(),
                infrahub: "http://localhost:8000".to_string(),
                prefect: "http://localhost:4200".to_string(),
                sonda: "http://localhost:8085".to_string(),
                set: Vec::new(),
            }
        );
    }

    #[test]
    fn a_value_of_only_spaces_is_not_a_set_address() {
        let urls = Urls::from_lookup(&[&|name: &str| match name {
            "LOKI_URL" => Some("http://loki:3100".to_string()),
            _ => Some(" \t ".to_string()),
        }]);
        assert_eq!(urls.set, [Service::Logs]);
        assert!(urls.is_set(Service::Logs));
        assert!(!urls.is_set(Service::Alerts));
        assert_eq!(Urls::defaults().set, []);
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Position {
        Flag(usize),
        Place(usize, &'static str),
    }

    fn positions(service: Service, flags: usize) -> Vec<Position> {
        let row = row(service);
        let names: Vec<&'static str> = [row.setting, row.old_setting]
            .into_iter()
            .flatten()
            .collect();
        (0..flags)
            .map(Position::Flag)
            .chain(
                (0..2).flat_map(|place| names.iter().map(move |name| Position::Place(place, name))),
            )
            .collect()
    }

    fn resolved(service: Service, flags: usize, set: &[(Position, &str)]) -> Option<String> {
        let at = |position: Position| {
            set.iter()
                .find(|(held, _)| *held == position)
                .map(|(_, value)| value.to_string())
        };
        let flag_values: Vec<Option<String>> =
            (0..flags).map(|flag| at(Position::Flag(flag))).collect();
        let flag_values: Vec<Option<&str>> = flag_values.iter().map(Option::as_deref).collect();
        let place = |index: usize| {
            move |name: &str| {
                set.iter()
                    .find(|(held, _)| matches!(held, Position::Place(p, n) if *p == index && *n == name))
                    .map(|(_, value)| value.to_string())
            }
        };
        given(service, &flag_values, &[&place(0), &place(1)])
    }

    const KINDS: [(Service, usize); 5] = [
        (Service::Metrics, 2),
        (Service::Logs, 2),
        (Service::Alerts, 3),
        (Service::Sot, 3),
        (Service::Flows, 2),
    ];

    #[test]
    fn given_takes_the_earlier_place_then_the_new_name() {
        for (service, flags) in KINDS {
            let all = positions(service, flags);
            for (first, earlier) in all.iter().enumerate() {
                for later in &all[first + 1..] {
                    let set = [
                        (*earlier, "http://127.0.0.1:19001"),
                        (*later, "http://127.0.0.1:19002"),
                    ];
                    assert_eq!(
                        resolved(service, flags, &set).as_deref(),
                        Some("http://127.0.0.1:19001"),
                        "{service:?} {earlier:?} before {later:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_blank_name_is_not_set_in_its_place() {
        for (service, flags) in KINDS {
            let all = positions(service, flags);
            for pair in all.windows(2) {
                for blank in ["", " \t "] {
                    let set = [(pair[0], blank), (pair[1], "http://127.0.0.1:19002")];
                    assert_eq!(
                        resolved(service, flags, &set).as_deref(),
                        Some("http://127.0.0.1:19002"),
                        "{service:?} {:?} blank as {blank:?}",
                        pair[0]
                    );
                }
            }
            let last = all[all.len() - 1];
            assert_eq!(
                resolved(service, flags, &[(last, " ")]),
                None,
                "{service:?}"
            );
        }
    }

    #[test]
    fn the_table_gives_the_default_address_and_the_probe_of_each_service() {
        let defaults = Urls::defaults();
        let found = targets(&defaults);
        assert_eq!(found.len(), SERVICES.len());
        for (row, target) in SERVICES.iter().zip(found) {
            assert_eq!(defaults.address(row.service), row.default, "{row:?}");
            assert_eq!(
                (target.service, target.base.as_str(), target.path),
                (row.service, row.default, row.health)
            );
        }
    }

    #[test]
    fn from_lookup_takes_a_set_address_and_falls_back_to_the_default_for_a_blank_one() {
        let urls = Urls::from_lookup(&[&|name: &str| match name {
            "LOKI_URL" => Some("http://loki:3100".to_string()),
            "INFRAHUB_ADDRESS" => Some("  ".to_string()),
            _ => None,
        }]);
        assert_eq!(urls.loki, "http://loki:3100");
        assert_eq!(urls.infrahub, Urls::defaults().infrahub);
    }

    #[test]
    fn from_lookup_reads_the_prefect_address() {
        let set = Urls::from_lookup(&[&|name: &str| match name {
            "PREFECT_API_URL" => Some("http://prefect.test:4200".to_string()),
            _ => None,
        }]);
        assert_eq!(set.prefect, "http://prefect.test:4200");

        let blank = Urls::from_lookup(&[&|name: &str| match name {
            "PREFECT_API_URL" => Some(" ".to_string()),
            _ => None,
        }]);
        assert_eq!(blank.prefect, Urls::defaults().prefect);
    }

    #[test]
    fn targets_are_the_seven_services_in_order_with_their_paths_and_default_bases() {
        let seen: Vec<(Service, String, &str)> = targets(&Urls::defaults())
            .into_iter()
            .map(|t| (t.service, t.base, t.path))
            .collect();
        let expected = [
            (Service::Grafana, "http://localhost:3000", "/api/health"),
            (Service::Metrics, "http://localhost:9090", "/-/ready"),
            (Service::Logs, "http://localhost:3001", "/ready"),
            (Service::Alerts, "http://localhost:9093", "/-/ready"),
            (Service::Sot, "http://localhost:8000", "/health"),
            (Service::Flows, "http://localhost:4200", "/api/health"),
            (Service::Sonda, "http://localhost:8085", "/health"),
        ];
        let expected: Vec<(Service, String, &str)> = expected
            .into_iter()
            .map(|(name, base, path)| (name, base.to_string(), path))
            .collect();
        assert_eq!(seen, expected);
    }

    #[test]
    fn targets_drop_every_trailing_slash_from_a_base() {
        let urls = Urls {
            grafana: "http://g:3000/".to_string(),
            sonda: "http://s:8085//".to_string(),
            ..Urls::defaults()
        };
        let found = targets(&urls);
        assert_eq!(found[0].base, "http://g:3000");
        assert_eq!(found[6].base, "http://s:8085");
    }

    #[test]
    fn the_prefect_probe_drops_a_trailing_api_from_the_address() {
        for given in ["http://prefect.test:4200/api", "http://prefect.test:4200"] {
            let urls = Urls {
                prefect: given.to_string(),
                ..Urls::defaults()
            };
            let found = &targets(&urls)[5];
            assert_eq!(
                format!("{}{}", found.base, found.path),
                "http://prefect.test:4200/api/health"
            );
        }
    }

    #[test]
    fn an_address_is_shown_without_its_login() {
        let cases = [
            (
                "http://nobs-t-x:nobs-t-not-a-secret@nobs-t-host:3000/path?q=a@b",
                "http://b",
            ),
            ("https://nobs-t-x@nobs-t-host", "https://nobs-t-host"),
            (
                "nobs-t-x:nobs-t-not-a-secret@nobs-t-host:9090",
                "nobs-t-host:9090",
            ),
            ("http://localhost:9090", "http://localhost:9090"),
            ("http://nobs-t-host/a@b", "http://nobs-t-host/a@b"),
        ];
        for (given, shown) in cases {
            assert_eq!(without_login(given), shown, "{given}");
            assert!(!without_login(given).contains("nobs-t-not-a-secret"));
        }
    }

    #[test]
    fn an_address_without_a_scheme_but_with_slashes_is_shown_without_its_login() {
        assert_eq!(
            without_login("//nobs-t-x:nobs-t-not-a-secret@127.0.0.1:1/"),
            "//127.0.0.1:1/"
        );
    }

    #[test]
    fn an_address_is_shown_without_a_login_that_holds_a_raw_delimiter() {
        let cases = [
            (
                "http://nobs-t-x:nobs-t-not/-a-secret@host:8080/x",
                "http://host:8080/x",
            ),
            (
                "http://nobs-t-x:nobs-t-not?-a-secret@host:8080/x",
                "http://host:8080/x",
            ),
            (
                "http://nobs-t-x:nobs-t-not#-a-secret@host:8080/x",
                "http://host:8080/x",
            ),
            ("HTTPS://nobs-t-x:nobs-t-not/-a-secret@host", "HTTPS://host"),
            ("http://nobs-t-x:12/nobs-t-not-a-secret@host", "http://host"),
            (
                "http://nobs-t-x:nobs-t-not@-a/-secret@host/x",
                "http://host/x",
            ),
            (
                "http://nobs-t-x:nobs-t-not@-a:12/-secret@host",
                "http://host",
            ),
            ("http://nobs-t/-x:nobs-t-not-a-secret@host", "http://host"),
            ("nobs-t-x:nobs-t-not://-a-secret@host", "host"),
            ("//nobs-t-x:nobs-t-not-a-secret@host/", "//host/"),
            (
                "http://nobs-t-x:nobs-t-not-a-secret@h:3000/path?q=a@b",
                "http://b",
            ),
            ("http://host/x?mail=a@b", "http://host/x?mail=a@b"),
            ("http://host/a@b", "http://host/a@b"),
            ("http://[::1]:8080/x", "http://[::1]:8080/x"),
            ("host:/x", "host:/x"),
            ("host:99999", "host:99999"),
            ("http://host:8080/users/@me", "http://me"),
            ("http://host/x?t=10:30&mail=a@b", "http://b"),
            ("http://[::1]/a@b", "http://b"),
        ];
        for (given, shown) in cases {
            assert_eq!(without_login(given), shown, "{given}");
            assert_eq!(without_login(shown), shown, "{given}");
        }
    }

    #[test]
    fn targets_rewrite_the_container_infrahub_address_and_drop_its_slash() {
        let urls = Urls {
            infrahub: "http://infrahub-server:8000".to_string(),
            ..Urls::defaults()
        };
        assert_eq!(targets(&urls)[4].base, "http://localhost:8000");

        let urls = Urls {
            infrahub: "http://10.0.0.5:8000/".to_string(),
            ..Urls::defaults()
        };
        assert_eq!(targets(&urls)[4].base, "http://10.0.0.5:8000");
    }

    #[test]
    fn each_row_is_labelled_by_its_kind_then_its_tool_and_a_one_word_row_once() {
        assert_eq!(
            SERVICES.map(|row| row.label()),
            [
                "grafana",
                "metrics (Prometheus)",
                "logs (Loki)",
                "alerts (Alertmanager)",
                "sot (Infrahub)",
                "flows (Prefect)",
                "sonda",
            ]
        );
    }

    #[test]
    fn the_label_reads_both_words_from_the_row() {
        let other = Row {
            tool: "nobs-t-Other",
            ..row(Service::Logs)
        };
        assert_eq!(other.label(), "logs (nobs-t-Other)");
    }

    #[test]
    fn the_timeout_is_three_seconds() {
        assert_eq!(TIMEOUT, Duration::from_secs(3));
    }

    #[test]
    fn a_200_reply_is_ok() {
        let stub = Stub::start(&[("GET", "/api/health", 200, "")]);
        let probe = probe(&target(Service::Grafana, stub.url(), "/api/health"));
        assert_eq!(probe.state, State::Ok);
    }

    #[test]
    fn a_503_reply_is_http_503() {
        let stub = Stub::start(&[("GET", "/-/ready", 503, "")]);
        let probe = probe(&target(Service::Metrics, stub.url(), "/-/ready"));
        assert_eq!(probe.state, State::Http(503));
    }

    #[test]
    fn a_2xx_status_is_ok_and_400_is_not() {
        let stub = Stub::start(&[("GET", "/a", 299, ""), ("GET", "/b", 400, "")]);
        assert_eq!(
            probe(&target(Service::Logs, stub.url(), "/a")).state,
            State::Ok
        );
        assert_eq!(
            probe(&target(Service::Logs, stub.url(), "/b")).state,
            State::Http(400)
        );
    }

    #[test]
    fn a_probe_keeps_its_target() {
        let stub = Stub::start(&[]);
        let wanted = target(Service::Logs, stub.url(), "/ready");
        assert_eq!(probe(&wanted).target, wanted);
    }

    #[test]
    fn a_probe_sends_one_get_to_the_base_plus_the_path() {
        let stub = Stub::start(&[]);
        probe(&target(Service::Alerts, stub.url(), "/-/ready"));

        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].path, "/-/ready");
    }

    #[test]
    fn a_closed_port_is_down_with_a_reason_that_has_no_url_prefix() {
        let url = closed_port_url();
        let probe = probe(&target(Service::Grafana, &url, "/api/health"));
        match probe.state {
            State::Down(reason) => assert!(!reason.starts_with("cannot reach"), "{reason}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_sonda_target_is_probed_at_health() {
        let stub = Stub::start(&[("GET", "/health", 200, "")]);
        let probe = probe(&target(Service::Sonda, stub.url(), "/health"));

        assert_eq!(probe.state, State::Ok);
        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].path, "/health");
    }

    #[test]
    fn a_sonda_503_is_http_503() {
        let stub = Stub::start(&[("GET", "/health", 503, "")]);
        let probe = probe(&target(Service::Sonda, stub.url(), "/health"));
        assert_eq!(probe.state, State::Http(503));
    }

    #[test]
    fn a_closed_sonda_port_is_down() {
        let url = closed_port_url();
        let probe = probe(&target(Service::Sonda, &url, "/health"));
        match probe.state {
            State::Down(reason) => assert!(!reason.starts_with("cannot reach"), "{reason}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_silent_server_is_down_after_the_timeout_not_after_ten_seconds() {
        let stub = Stub::start_silent(Duration::from_secs(20));
        let started = Instant::now();

        let probe = probe(&target(Service::Grafana, stub.url(), "/api/health"));

        assert!(matches!(probe.state, State::Down(_)), "{:?}", probe.state);
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_silent_sonda_is_down_after_the_timeout_not_after_ten_seconds() {
        let stub = Stub::start_silent(Duration::from_secs(20));
        let started = Instant::now();

        let probe = probe(&target(Service::Sonda, stub.url(), "/health"));

        assert!(matches!(probe.state, State::Down(_)), "{:?}", probe.state);
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn probe_all_probes_the_seven_targets_one_after_another_in_order() {
        let stub = Stub::start(&[
            ("GET", "/api/health", 200, ""),
            ("GET", "/-/ready", 503, ""),
            ("GET", "/ready", 200, ""),
        ]);

        let probes = probe_all(&urls_all_at(stub.url()));

        let seen: Vec<(Service, &State)> = probes
            .iter()
            .map(|p| (p.target.service, &p.state))
            .collect();
        assert_eq!(
            seen,
            [
                (Service::Grafana, &State::Ok),
                (Service::Metrics, &State::Http(503)),
                (Service::Logs, &State::Ok),
                (Service::Alerts, &State::Http(503)),
                (Service::Sot, &State::Http(404)),
                (Service::Flows, &State::Ok),
                (Service::Sonda, &State::Http(404)),
            ]
        );
        let paths: Vec<String> = stub.requests().into_iter().map(|r| r.path).collect();
        assert_eq!(
            paths,
            [
                "/api/health",
                "/-/ready",
                "/ready",
                "/-/ready",
                "/health",
                "/api/health",
                "/health"
            ]
        );
    }
}
