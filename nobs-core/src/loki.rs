use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use ureq::Agent;

use crate::http;
use crate::prometheus::{parse_matrix, Series};
use crate::status::{row, without_login, Service};

pub const DEFAULT_URL: &str = row(Service::Logs).default;

const TIMEOUT: Duration = Duration::from_secs(10);
const PATH: &str = "/loki/api/v1/query_range";
const SERIES_PATH: &str = "/loki/api/v1/series";
const BUILDINFO_PATH: &str = "/loki/api/v1/status/buildinfo";
const BODY_CUT: usize = 200;
const NANOSECONDS_PER_SECOND: u128 = 1_000_000_000;
const NANOSECONDS_PER_MINUTE: u128 = 60_000_000_000;

type Labels = BTreeMap<String, String>;

pub struct Loki {
    url: String,
    agent: Agent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub nanoseconds: i64,
    pub text: String,
}

impl Line {
    pub fn message(&self) -> Option<String> {
        let record: Value = serde_json::from_str(&self.text).ok()?;
        record.get("message")?.as_str().map(str::to_string)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Reach {
        url: String,
        reason: String,
    },
    Status {
        status: u16,
        path: String,
        body: String,
    },
    Body(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = row(Service::Logs).word;
        match self {
            Error::Reach { url, reason } => {
                write!(f, "cannot reach {}: {reason}", without_login(url))
            }
            Error::Status { status, path, body } => {
                let body: String = body.chars().take(BODY_CUT).collect();
                write!(f, "the {word} service answered {status} on {path}: {body}")
            }
            Error::Body(reason) => {
                write!(
                    f,
                    "the {word} service answered with text nobs cannot read: {reason}"
                )
            }
        }
    }
}

impl Loki {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into().trim_end_matches('/').to_string(),
            agent: http::agent(TIMEOUT),
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn query_range(
        &self,
        query: &str,
        minutes: u64,
        limit: u64,
        now: SystemTime,
    ) -> Result<Vec<Line>, Error> {
        let labelled = self.query_range_labelled(query, minutes, limit, now)?;
        Ok(labelled.into_iter().map(|(_, line)| line).collect())
    }

    pub fn query_range_labelled(
        &self,
        query: &str,
        minutes: u64,
        limit: u64,
        now: SystemTime,
    ) -> Result<Vec<(Labels, Line)>, Error> {
        let end = nanoseconds_since_1970(now);
        let window =
            i64::try_from(u128::from(minutes) * NANOSECONDS_PER_MINUTE).unwrap_or(i64::MAX);
        let start = end.saturating_sub(window).max(0);
        let sent = self
            .agent
            .get(format!("{}{PATH}", self.url))
            .query("query", query)
            .query("start", start.to_string())
            .query("end", end.to_string())
            .query("limit", limit.to_string())
            .query("direction", "BACKWARD")
            .call();
        let reply = http::read(&self.url, sent).map_err(|error| Error::Reach {
            url: self.url.clone(),
            reason: http::reason(error, &self.url),
        })?;
        if reply.status >= 400 {
            return Err(Error::Status {
                status: reply.status,
                path: PATH.to_string(),
                body: reply.body,
            });
        }
        let mut lines = parse(&reply.body).map_err(Error::Body)?;
        lines.sort_by_key(|(_, line)| Reverse(line.nanoseconds));
        lines.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(lines)
    }

    pub fn series(
        &self,
        matcher: &str,
        seconds: u64,
        now: SystemTime,
    ) -> Result<Vec<BTreeMap<String, String>>, Error> {
        let end = nanoseconds_since_1970(now);
        let window =
            i64::try_from(u128::from(seconds) * NANOSECONDS_PER_SECOND).unwrap_or(i64::MAX);
        let start = end.saturating_sub(window).max(0);
        let sent = self
            .agent
            .get(format!("{}{SERIES_PATH}", self.url))
            .query("match[]", matcher)
            .query("start", start.to_string())
            .query("end", end.to_string())
            .call();
        let reply = http::read(&self.url, sent).map_err(|error| Error::Reach {
            url: self.url.clone(),
            reason: http::reason(error, &self.url),
        })?;
        if reply.status >= 400 {
            return Err(Error::Status {
                status: reply.status,
                path: SERIES_PATH.to_string(),
                body: reply.body,
            });
        }
        parse_series(&reply.body).map_err(Error::Body)
    }

    pub fn metric_range(
        &self,
        query: &str,
        start: i64,
        end: i64,
        step: u64,
    ) -> Result<Vec<Series>, Error> {
        let nanoseconds = |seconds: i64| seconds.saturating_mul(1_000_000_000).to_string();
        let sent = self
            .agent
            .get(format!("{}{PATH}", self.url))
            .query("query", query)
            .query("start", nanoseconds(start))
            .query("end", nanoseconds(end))
            .query("step", step.to_string())
            .call();
        let reply = http::read(&self.url, sent).map_err(|error| Error::Reach {
            url: self.url.clone(),
            reason: http::reason(error, &self.url),
        })?;
        if reply.status >= 400 {
            return Err(Error::Status {
                status: reply.status,
                path: PATH.to_string(),
                body: reply.body,
            });
        }
        parse_matrix(&reply.body).map_err(Error::Body)
    }

    pub fn version(&self) -> Result<String, Error> {
        let sent = self
            .agent
            .get(format!("{}{BUILDINFO_PATH}", self.url))
            .call();
        let reply = http::read(&self.url, sent).map_err(|error| Error::Reach {
            url: self.url.clone(),
            reason: http::reason(error, &self.url),
        })?;
        if reply.status >= 400 {
            return Err(Error::Status {
                status: reply.status,
                path: BUILDINFO_PATH.to_string(),
                body: reply.body,
            });
        }
        serde_json::from_str::<Value>(&reply.body)
            .ok()
            .and_then(|answer| Some(answer.get("version")?.as_str()?.to_string()))
            .ok_or_else(|| Error::Body("the reply has no version".to_string()))
    }
}

pub fn rca_selector(device: Option<&str>) -> String {
    match device {
        Some(device) => format!(r#"{{source="prefect", ai_rca="true", device="{device}"}}"#),
        None => r#"{source="prefect", ai_rca="true"}"#.to_string(),
    }
}

fn nanoseconds_since_1970(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |elapsed| {
        i64::try_from(elapsed.as_nanos()).unwrap_or(i64::MAX)
    })
}

fn parse(body: &str) -> Result<Vec<(Labels, Line)>, String> {
    let answer: Value =
        serde_json::from_str(body).map_err(|_| "the reply is not JSON".to_string())?;
    let streams = answer
        .pointer("/data/result")
        .and_then(Value::as_array)
        .ok_or("the reply has no data.result list")?;
    let mut lines = Vec::new();
    for stream in streams {
        let labels: BTreeMap<String, String> =
            serde_json::from_value(stream["stream"].clone()).unwrap_or_default();
        for pair in stream["values"].as_array().into_iter().flatten() {
            let (Some(nanoseconds), Some(text)) = (
                pair[0].as_str().and_then(|text| text.parse().ok()),
                pair[1].as_str(),
            ) else {
                return Err("a line of the reply is not a pair of nanoseconds and text".to_string());
            };
            lines.push((
                labels.clone(),
                Line {
                    nanoseconds,
                    text: text.to_string(),
                },
            ));
        }
    }
    Ok(lines)
}

fn parse_series(body: &str) -> Result<Vec<BTreeMap<String, String>>, String> {
    let answer: Value =
        serde_json::from_str(body).map_err(|_| "the reply is not JSON".to_string())?;
    let data = answer
        .get("data")
        .filter(|data| data.is_array())
        .ok_or("the reply has no data list")?;
    serde_json::from_value(data.clone())
        .map_err(|_| "an entry of the data list is not a map of labels".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::stub::{Stub, CLOSED_URL};

    const ROUTE: &str = "/loki/api/v1/query_range*";
    const SERIES_ROUTE: &str = "/loki/api/v1/series*";
    const NOW_SECONDS: u64 = 1_793_960_400;
    const TWO_STREAMS: &str = r#"{"status":"success","data":{"resultType":"streams","result":[
        {"stream":{"device":"srl1"},"values":[["1793960390000000000","a-new"],["1793960300000000000","a-old"]]},
        {"stream":{"device":"srl2"},"values":[["1793960395000000000","b-newest"],["1793960350000000000","b-mid"]]}
    ]}}"#;

    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(NOW_SECONDS)
    }

    #[test]
    fn the_reach_error_text_holds_the_address_without_its_login() {
        let text = Error::Reach {
            url: "http://nobs-t-x:nobs-t-not-a-secret@127.0.0.1:1/".to_string(),
            reason: "connection refused".to_string(),
        }
        .to_string();

        assert!(!text.contains("nobs-t-x"), "{text}");
        assert!(!text.contains("nobs-t-not-a-secret"), "{text}");
        assert!(text.contains("127.0.0.1:1"), "{text}");
    }

    fn closed_port_url() -> String {
        CLOSED_URL.to_string()
    }

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn the_rca_selector_names_the_device_when_given() {
        assert_eq!(rca_selector(None), r#"{source="prefect", ai_rca="true"}"#);
        assert_eq!(
            rca_selector(Some("srl1")),
            r#"{source="prefect", ai_rca="true", device="srl1"}"#
        );
    }

    #[test]
    fn new_drops_every_trailing_slash() {
        assert_eq!(Loki::new("http://loki:3001//").url(), "http://loki:3001");
    }

    #[test]
    fn query_range_sends_one_get_with_the_query_the_window_the_limit_and_backward() {
        let stub = Stub::start(&[("GET", ROUTE, 200, TWO_STREAMS)]);

        Loki::new(stub.url())
            .query_range(r#"{source="prefect"}"#, 5, 2, now())
            .unwrap();

        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        let (path, parameters) = requests[0].path.split_once('?').unwrap();
        assert_eq!(path, "/loki/api/v1/query_range");
        assert_eq!(
            parameters.split('&').collect::<Vec<_>>(),
            [
                "query=%7Bsource%3D%22prefect%22%7D",
                "start=1793960100000000000",
                "end=1793960400000000000",
                "limit=2",
                "direction=BACKWARD",
            ]
        );
    }

    #[test]
    fn a_query_with_spaces_and_regex_characters_is_sent_without_a_raw_space() {
        let stub = Stub::start(&[("GET", ROUTE, 200, TWO_STREAMS)]);

        Loki::new(stub.url())
            .query_range(
                r#"{device="srl1"} != "license" |~ "(bgp|BGP)""#,
                10,
                20,
                now(),
            )
            .unwrap();

        let path = &stub.requests()[0].path;
        assert!(!path.contains(' '), "{path}");
        assert!(!path.contains('"'), "{path}");
        assert!(!path.contains('{'), "{path}");
    }

    #[test]
    fn the_values_of_every_stream_come_back_newest_first_and_cut_to_the_limit() {
        let stub = Stub::start(&[
            ("GET", ROUTE, 200, TWO_STREAMS),
            ("GET", ROUTE, 200, TWO_STREAMS),
        ]);
        let loki = Loki::new(stub.url());

        let all = loki.query_range("q", 10, 10, now()).unwrap();
        let cut = loki.query_range("q", 10, 3, now()).unwrap();

        assert_eq!(texts(&all), ["b-newest", "a-new", "b-mid", "a-old"]);
        assert_eq!(all[0].nanoseconds, 1_793_960_395_000_000_000);
        assert_eq!(texts(&cut), ["b-newest", "a-new", "b-mid"]);
    }

    #[test]
    fn query_range_labelled_gives_each_line_the_labels_of_its_stream_newest_first_and_cut() {
        let body = r#"{"status":"success","data":{"resultType":"streams","result":[
            {"stream":{"device":"srl1","level":"err"},"values":[["1793960390000000000","a-new"],["1793960300000000000","a-old"]]},
            {"stream":{"device":"srl2"},"values":[["1793960395000000000","b-newest"]]},
            {"stream":{"pipeline":"vector"},"values":[["1793960350000000000","c-mid"]]}
        ]}}"#;
        let stub = Stub::start(&[("GET", ROUTE, 200, body), ("GET", ROUTE, 200, body)]);
        let loki = Loki::new(stub.url());
        let labels = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        };

        let all = loki.query_range_labelled("q", 10, 10, now()).unwrap();
        let cut = loki.query_range_labelled("q", 10, 2, now()).unwrap();

        let seen: Vec<(BTreeMap<String, String>, &str)> = all
            .iter()
            .map(|(labels, line)| (labels.clone(), line.text.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                (labels(&[("device", "srl2")]), "b-newest"),
                (labels(&[("device", "srl1"), ("level", "err")]), "a-new"),
                (labels(&[("pipeline", "vector")]), "c-mid"),
                (labels(&[("device", "srl1"), ("level", "err")]), "a-old"),
            ]
        );
        assert_eq!(all[0].1.nanoseconds, 1_793_960_395_000_000_000);
        assert_eq!(cut, all[..2]);
    }

    #[test]
    fn a_stream_without_labels_gives_its_lines_an_empty_label_map() {
        let stub = Stub::start(&[(
            "GET",
            ROUTE,
            200,
            r#"{"data":{"result":[{"values":[["1793960390000000000","x"]]}]}}"#,
        )]);

        let lines = Loki::new(stub.url())
            .query_range_labelled("q", 10, 20, now())
            .unwrap();

        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].0, BTreeMap::new());
        assert_eq!(lines[0].1.text, "x");
    }

    #[test]
    fn an_empty_result_is_an_empty_list() {
        let stub = Stub::start(&[(
            "GET",
            ROUTE,
            200,
            r#"{"status":"success","data":{"resultType":"streams","result":[]}}"#,
        )]);

        assert_eq!(
            Loki::new(stub.url()).query_range("q", 10, 20, now()),
            Ok(vec![])
        );
    }

    #[test]
    fn a_huge_number_of_minutes_starts_at_zero_and_does_not_panic() {
        let stub = Stub::start(&[("GET", ROUTE, 200, TWO_STREAMS)]);

        Loki::new(stub.url())
            .query_range("q", u64::MAX, u64::MAX, now())
            .unwrap();

        let path = &stub.requests()[0].path;
        assert!(path.contains("&start=0&"), "{path}");
        assert!(path.contains(&format!("&limit={}&", u64::MAX)), "{path}");
    }

    #[test]
    fn a_status_of_400_or_more_is_a_status_error_with_the_path_and_the_body() {
        let stub = Stub::start(&[("GET", ROUTE, 500, "boom")]);

        assert_eq!(
            Loki::new(stub.url()).query_range("q", 10, 20, now()),
            Err(Error::Status {
                status: 500,
                path: "/loki/api/v1/query_range".to_string(),
                body: "boom".to_string()
            })
        );
    }

    #[test]
    fn a_reply_that_is_not_the_loki_shape_is_a_body_error() {
        let bodies = [
            "not json",
            "{}",
            r#"{"data":{"result":[{"values":[["soon","x"]]}]}}"#,
            r#"{"data":{"result":[{"values":[["1793960390000000000"]]}]}}"#,
        ];
        let routes: Vec<(&str, &str, u16, &str)> = bodies
            .iter()
            .map(|body| ("GET", ROUTE, 200, *body))
            .collect();
        let stub = Stub::start(&routes);
        let loki = Loki::new(stub.url());

        for body in bodies {
            let result = loki.query_range("q", 10, 20, now());
            assert!(matches!(result, Err(Error::Body(_))), "{body}: {result:?}");
        }
    }

    #[test]
    fn no_listener_is_a_reach_error_with_the_url_and_a_reason_without_the_prefix() {
        let url = closed_port_url();

        match Loki::new(&url).query_range("q", 10, 20, now()) {
            Err(Error::Reach { url: seen, reason }) => {
                assert_eq!(seen, url);
                assert!(!reason.is_empty());
                assert!(!reason.starts_with("cannot reach"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_call_gives_up_on_an_answer_that_comes_after_ten_seconds() {
        let stub = Stub::start_after(Duration::from_secs(12), &[("GET", ROUTE, 200, TWO_STREAMS)]);

        let result = Loki::new(stub.url()).query_range("q", 10, 20, now());

        assert!(matches!(result, Err(Error::Reach { .. })), "{result:?}");
    }

    #[test]
    fn the_error_texts_are_the_ones_the_commands_print() {
        assert_eq!(
            Error::Reach {
                url: "http://localhost:3001".to_string(),
                reason: "connection refused".to_string()
            }
            .to_string(),
            "cannot reach http://localhost:3001: connection refused"
        );
        assert_eq!(
            Error::Status {
                status: 500,
                path: "/loki/api/v1/query_range".to_string(),
                body: "x".repeat(300)
            }
            .to_string(),
            format!(
                "the logs service answered 500 on /loki/api/v1/query_range: {}",
                "x".repeat(200)
            )
        );
        assert_eq!(
            Error::Body("the reply is not JSON".to_string()).to_string(),
            "the logs service answered with text nobs cannot read: the reply is not JSON"
        );
    }

    #[test]
    fn message_reads_the_message_field_of_both_shapes_and_none_for_plain_text() {
        let line = |text: &str| Line {
            nanoseconds: 1,
            text: text.to_string(),
        };
        let nested = line(
            r#"{"timestamp":"2026-11-09T13:51:07.170Z","severity":"error","message":"BGP neighbor 10.1.99.2: connection refused","labels":{"device":"srl1"},"fields":{}}"#,
        );
        let flat = line(
            r#"{"message":"Interface ethernet-1/11 down","level":"err","hostname":"srl2","sonda":{"scenario":"flap"}}"#,
        );

        assert_eq!(
            nested.message().as_deref(),
            Some("BGP neighbor 10.1.99.2: connection refused")
        );
        assert_eq!(
            flat.message().as_deref(),
            Some("Interface ethernet-1/11 down")
        );
        assert_eq!(line("level=info msg=started").message(), None);
        assert_eq!(line(r#"{"severity":"info"}"#).message(), None);
        assert_eq!(line(r#"{"message":5}"#).message(), None);
    }

    #[test]
    fn series_sends_the_matcher_and_the_window_and_reads_the_label_maps() {
        let stub = Stub::start(&[(
            "GET",
            SERIES_ROUTE,
            200,
            r#"{"status":"success","data":[{"pipeline":"direct","device":"srl1"},{"pipeline":"vector"}]}"#,
        )]);

        let series = Loki::new(stub.url())
            .series(r#"{vendor_facility_process="UPDOWN"}"#, 300, now())
            .unwrap();

        assert_eq!(
            series,
            [
                BTreeMap::from([
                    ("device".to_string(), "srl1".to_string()),
                    ("pipeline".to_string(), "direct".to_string())
                ]),
                BTreeMap::from([("pipeline".to_string(), "vector".to_string())]),
            ]
        );
        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        let (path, parameters) = requests[0].path.split_once('?').unwrap();
        assert_eq!(path, "/loki/api/v1/series");
        assert_eq!(
            parameters.split('&').collect::<Vec<_>>(),
            [
                "match%5B%5D=%7Bvendor_facility_process%3D%22UPDOWN%22%7D",
                "start=1793960100000000000",
                "end=1793960400000000000",
            ]
        );
    }

    #[test]
    fn metric_range_sends_the_query_the_window_and_the_step_and_reads_the_matrix() {
        let stub = Stub::start(&[(
            "GET",
            ROUTE,
            200,
            r#"{"status":"success","data":{"resultType":"matrix","result":[
                {"metric":{},"values":[[1793960340,"12"],[1793960400,"0"]]}
            ]}}"#,
        )]);

        let series = Loki::new(stub.url())
            .metric_range(
                r#"sum(count_over_time({device=~".+"}[60s]))"#,
                1793958600,
                1793960400,
                60,
            )
            .unwrap();

        assert_eq!(
            series,
            [Series {
                labels: BTreeMap::new(),
                points: vec![(1793960340, 12.0), (1793960400, 0.0)]
            }]
        );
        let requests = stub.requests();
        let (path, parameters) = requests[0].path.split_once('?').unwrap();
        assert_eq!(path, "/loki/api/v1/query_range");
        assert_eq!(
            parameters.split('&').collect::<Vec<_>>(),
            [
                "query=sum(count_over_time(%7Bdevice%3D~%22.%2B%22%7D%5B60s%5D))",
                "start=1793958600000000000",
                "end=1793960400000000000",
                "step=60",
            ]
        );
    }

    #[test]
    fn series_with_an_empty_data_list_is_empty() {
        let stub = Stub::start(&[("GET", SERIES_ROUTE, 200, r#"{"data": []}"#)]);

        assert_eq!(
            Loki::new(stub.url()).series("{a=\"b\"}", 300, now()),
            Ok(vec![])
        );
    }

    #[test]
    fn series_with_a_reply_that_has_no_data_list_is_a_body_error() {
        let stub = Stub::start(&[("GET", SERIES_ROUTE, 200, "{}")]);

        let result = Loki::new(stub.url()).series("{a=\"b\"}", 300, now());

        assert!(matches!(result, Err(Error::Body(_))), "{result:?}");
    }

    #[test]
    fn series_with_a_status_of_400_or_more_is_a_status_error_with_the_series_path() {
        let stub = Stub::start(&[("GET", SERIES_ROUTE, 400, "bad matcher")]);

        assert_eq!(
            Loki::new(stub.url()).series("{a=\"b\"}", 300, now()),
            Err(Error::Status {
                status: 400,
                path: "/loki/api/v1/series".to_string(),
                body: "bad matcher".to_string()
            })
        );
    }

    #[test]
    fn a_prefix_route_moves_through_its_replies_for_requests_with_different_paths() {
        let stub = Stub::start(&[
            ("GET", "/q/*", 200, "first"),
            ("GET", "/q/*", 200, "second"),
            ("GET", "/exact", 200, "exact"),
        ]);
        let url = stub.url();
        let wait = Duration::from_secs(5);

        let answers: Vec<String> = ["/q/a?x=1", "/q/b?x=2", "/exact", "/other"]
            .iter()
            .map(|path| http::get(&format!("{url}{path}"), wait).unwrap())
            .map(|reply| format!("{} {}", reply.status, reply.body))
            .collect();

        assert_eq!(answers, ["200 first", "200 second", "200 exact", "404 "]);
        assert_eq!(stub.requests()[1].path, "/q/b?x=2");
    }

    #[test]
    fn version_asks_the_build_info_and_returns_its_version() {
        let stub = Stub::start(&[(
            "GET",
            "/loki/api/v1/status/buildinfo",
            200,
            r#"{"version":"3.3.2","revision":"x"}"#,
        )]);

        assert_eq!(Loki::new(stub.url()).version(), Ok("3.3.2".to_string()));
        assert_eq!(stub.requests().len(), 1);
    }

    #[test]
    fn a_build_info_without_a_version_is_a_body_error() {
        let stub = Stub::start(&[("GET", "/loki/api/v1/status/buildinfo", 200, "{}")]);

        assert!(matches!(
            Loki::new(stub.url()).version(),
            Err(Error::Body(_))
        ));
    }
}
