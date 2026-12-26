use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use serde_json::Value;
use ureq::Agent;

use crate::http;
use crate::status::{row, without_login, Service};

pub const DEFAULT_URL: &str = row(Service::Metrics).default;

const TIMEOUT: Duration = Duration::from_secs(10);
const PATH: &str = "/api/v1/query";
const RANGE_PATH: &str = "/api/v1/query_range";
const BUILDINFO_PATH: &str = "/api/v1/status/buildinfo";
const BODY_CUT: usize = 200;

pub struct Prometheus {
    url: String,
    agent: Agent,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub labels: BTreeMap<String, String>,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub labels: BTreeMap<String, String>,
    pub points: Vec<(i64, f64)>,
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
        let word = row(Service::Metrics).word;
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

impl Prometheus {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into().trim_end_matches('/').to_string(),
            agent: http::agent(TIMEOUT),
        }
    }

    pub fn with_timeout(self, timeout: Duration) -> Self {
        Self {
            agent: http::agent(timeout),
            ..self
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn instant(&self, query: &str) -> Result<Option<f64>, Error> {
        parse(&self.body(PATH, &[("query", query.to_string())])?).map_err(Error::Body)
    }

    pub fn samples(&self, query: &str) -> Result<Vec<Sample>, Error> {
        parse_samples(&self.body(PATH, &[("query", query.to_string())])?).map_err(Error::Body)
    }

    pub fn range(
        &self,
        query: &str,
        start: i64,
        end: i64,
        step: u64,
    ) -> Result<Vec<Series>, Error> {
        let params = [
            ("query", query.to_string()),
            ("start", start.to_string()),
            ("end", end.to_string()),
            ("step", step.to_string()),
        ];
        parse_matrix(&self.body(RANGE_PATH, &params)?).map_err(Error::Body)
    }

    pub fn version(&self) -> Result<String, Error> {
        let body = self.body(BUILDINFO_PATH, &[])?;
        serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|answer| Some(answer.pointer("/data/version")?.as_str()?.to_string()))
            .ok_or_else(|| Error::Body("the reply has no data.version".to_string()))
    }

    fn body(&self, path: &str, params: &[(&str, String)]) -> Result<String, Error> {
        let sent = self
            .agent
            .get(format!("{}{path}", self.url))
            .query_pairs(params.iter().map(|(name, value)| (*name, value.as_str())))
            .call();
        let reply = http::read(&self.url, sent).map_err(|error| Error::Reach {
            url: self.url.clone(),
            reason: http::reason(error, &self.url),
        })?;
        if reply.status >= 400 {
            return Err(Error::Status {
                status: reply.status,
                path: path.to_string(),
                body: reply.body,
            });
        }
        Ok(reply.body)
    }
}

fn parse(body: &str) -> Result<Option<f64>, String> {
    let answer: Value =
        serde_json::from_str(body).map_err(|_| "the reply is not JSON".to_string())?;
    let result = answer
        .pointer("/data/result")
        .and_then(Value::as_array)
        .ok_or("the reply has no data.result list")?;
    let Some(first) = result.first() else {
        return Ok(None);
    };
    first
        .pointer("/value/1")
        .and_then(Value::as_str)
        .and_then(|text| text.parse().ok())
        .map(Some)
        .ok_or_else(|| "the first result has no number in value".to_string())
}

fn parse_samples(body: &str) -> Result<Vec<Sample>, String> {
    let answer: Value =
        serde_json::from_str(body).map_err(|_| "the reply is not JSON".to_string())?;
    let result = answer
        .pointer("/data/result")
        .and_then(Value::as_array)
        .ok_or("the reply has no data.result list")?;
    Ok(result.iter().filter_map(sample).collect())
}

fn sample(entry: &Value) -> Option<Sample> {
    let value = entry.pointer("/value/1")?.as_str()?.parse().ok()?;
    let labels = entry
        .get("metric")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, label)| Some((name.clone(), label.as_str()?.to_string())))
        .collect();
    Some(Sample { labels, value })
}

pub(crate) fn parse_matrix(body: &str) -> Result<Vec<Series>, String> {
    let answer: Value =
        serde_json::from_str(body).map_err(|_| "the reply is not JSON".to_string())?;
    let result = answer
        .pointer("/data/result")
        .and_then(Value::as_array)
        .ok_or("the reply has no data.result list")?;
    result.iter().map(series).collect()
}

fn series(entry: &Value) -> Result<Series, String> {
    let labels = entry
        .get("metric")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, label)| Some((name.clone(), label.as_str()?.to_string())))
        .collect();
    let points = entry["values"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|pair| Some((pair[0].as_f64()? as i64, pair[1].as_str()?.parse().ok()?)))
        .collect::<Option<_>>()
        .ok_or("a point of the reply is not a pair of seconds and a number")?;
    Ok(Series { labels, points })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::stub::{Stub, CLOSED_URL};

    const ROUTE: &str = "/api/v1/query*";
    const QUERY: &str = r#"bgp_admin_state{device="srl1",peer_address="10.1.99.2",afi_safi_name="ipv4-unicast",name="default"}"#;
    const ONE_SERIES: &str = r#"{"status":"success","data":{"resultType":"vector","result":[{"metric":{},"value":[1793960400,"1"]}]}}"#;
    const NO_SERIES: &str = r#"{"status":"success","data":{"resultType":"vector","result":[]}}"#;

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

    #[test]
    fn new_drops_every_trailing_slash() {
        assert_eq!(
            Prometheus::new("http://prom:9090//").url(),
            "http://prom:9090"
        );
    }

    #[test]
    fn instant_sends_one_get_with_the_query_percent_encoded_and_returns_the_value() {
        let stub = Stub::start(&[("GET", ROUTE, 200, ONE_SERIES)]);

        let value = Prometheus::new(stub.url()).instant(QUERY);

        assert_eq!(value, Ok(Some(1.0)));
        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        let path = &requests[0].path;
        assert!(
            path.starts_with("/api/v1/query?query=bgp_admin_state%7Bdevice%3D%22srl1%22"),
            "{path}"
        );
        assert!(!path.contains([' ', '{', '"']), "{path}");
    }

    #[test]
    fn a_number_that_is_not_whole_comes_back_as_it_is() {
        let stub = Stub::start(&[(
            "GET",
            ROUTE,
            200,
            r#"{"data":{"result":[{"value":[1793960400,"0.5"]}]}}"#,
        )]);

        assert_eq!(Prometheus::new(stub.url()).instant("up"), Ok(Some(0.5)));
    }

    #[test]
    fn an_empty_result_is_none() {
        let stub = Stub::start(&[("GET", ROUTE, 200, NO_SERIES)]);

        assert_eq!(Prometheus::new(stub.url()).instant(QUERY), Ok(None));
    }

    #[test]
    fn a_status_of_400_or_more_is_a_status_error_with_the_path_and_the_body() {
        let stub = Stub::start(&[("GET", ROUTE, 400, "bad query")]);

        assert_eq!(
            Prometheus::new(stub.url()).instant(QUERY),
            Err(Error::Status {
                status: 400,
                path: "/api/v1/query".to_string(),
                body: "bad query".to_string()
            })
        );
    }

    #[test]
    fn a_reply_that_is_not_the_prometheus_shape_is_a_body_error() {
        let bodies = [
            "not json",
            "{}",
            r#"{"data":{"result":[{"value":[1793960400,"soon"]}]}}"#,
            r#"{"data":{"result":[{"value":[1793960400,1]}]}}"#,
        ];
        let routes: Vec<(&str, &str, u16, &str)> = bodies
            .iter()
            .map(|body| ("GET", ROUTE, 200, *body))
            .collect();
        let stub = Stub::start(&routes);
        let prometheus = Prometheus::new(stub.url());

        for body in bodies {
            let result = prometheus.instant(QUERY);
            assert!(matches!(result, Err(Error::Body(_))), "{body}: {result:?}");
        }
    }

    #[test]
    fn samples_keeps_every_result_with_its_labels() {
        let stub = Stub::start(&[(
            "GET",
            ROUTE,
            200,
            r#"{"status":"success","data":{"resultType":"vector","result":[
                {"metric":{"__name__":"bgp_oper_state","device":"srl1","peer_address":"10.1.2.2"},"value":[1793960400,"1"]},
                {"metric":{"__name__":"interface_oper_state","device":"srl2","name":"ethernet-1/11"},"value":[1793960400,"2"]},
                {"metric":{"__name__":"bad"},"value":[1793960400,"soon"]}
            ]}}"#,
        )]);

        let samples = Prometheus::new(stub.url())
            .samples(r#"{__name__=~"bgp_oper_state|interface_oper_state"}"#)
            .unwrap();

        let labels = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect()
        };
        assert_eq!(
            samples,
            [
                Sample {
                    labels: labels(&[
                        ("__name__", "bgp_oper_state"),
                        ("device", "srl1"),
                        ("peer_address", "10.1.2.2")
                    ]),
                    value: 1.0
                },
                Sample {
                    labels: labels(&[
                        ("__name__", "interface_oper_state"),
                        ("device", "srl2"),
                        ("name", "ethernet-1/11")
                    ]),
                    value: 2.0
                },
            ]
        );
        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert!(
            requests[0]
                .path
                .starts_with("/api/v1/query?query=%7B__name__"),
            "{}",
            requests[0].path
        );
    }

    #[test]
    fn range_sends_the_query_and_the_window_and_reads_every_series_with_its_points() {
        let stub = Stub::start(&[(
            "GET",
            "/api/v1/query_range*",
            200,
            r#"{"status":"success","data":{"resultType":"matrix","result":[
                {"metric":{"device":"srl1"},"values":[[1793960340,"3"],[1793960400.5,"0"]]},
                {"metric":{},"values":[[1793960400,"1.5"]]}
            ]}}"#,
        )]);

        let series = Prometheus::new(stub.url())
            .range("sum by (device) (up)", 1793958600, 1793960400, 30)
            .unwrap();

        assert_eq!(
            series,
            [
                Series {
                    labels: BTreeMap::from([("device".to_string(), "srl1".to_string())]),
                    points: vec![(1793960340, 3.0), (1793960400, 0.0)]
                },
                Series {
                    labels: BTreeMap::new(),
                    points: vec![(1793960400, 1.5)]
                },
            ]
        );
        let path = &stub.requests()[0].path;
        assert_eq!(
            path,
            "/api/v1/query_range?query=sum%20by%20(device)%20(up)&start=1793958600&end=1793960400&step=30"
        );
    }

    #[test]
    fn range_with_a_point_that_is_not_a_number_is_a_body_error() {
        let stub = Stub::start(&[(
            "GET",
            "/api/v1/query_range*",
            200,
            r#"{"data":{"result":[{"metric":{},"values":[[1793960400,"soon"]]}]}}"#,
        )]);

        let result = Prometheus::new(stub.url()).range("up", 0, 60, 15);

        assert!(matches!(result, Err(Error::Body(_))), "{result:?}");
    }

    #[test]
    fn no_listener_is_a_reach_error_with_the_url_and_a_reason_without_the_prefix() {
        let url = closed_port_url();

        match Prometheus::new(&url).instant(QUERY) {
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
        let stub = Stub::start_after(Duration::from_secs(12), &[("GET", ROUTE, 200, ONE_SERIES)]);

        let result = Prometheus::new(stub.url()).instant(QUERY);

        assert!(matches!(result, Err(Error::Reach { .. })), "{result:?}");
    }

    #[test]
    fn the_error_texts_are_the_ones_the_commands_print() {
        assert_eq!(
            Error::Reach {
                url: "http://localhost:9090".to_string(),
                reason: "connection refused".to_string()
            }
            .to_string(),
            "cannot reach http://localhost:9090: connection refused"
        );
        assert_eq!(
            Error::Status {
                status: 400,
                path: "/api/v1/query".to_string(),
                body: "x".repeat(300)
            }
            .to_string(),
            format!(
                "the metrics service answered 400 on /api/v1/query: {}",
                "x".repeat(200)
            )
        );
        assert_eq!(
            Error::Body("the reply is not JSON".to_string()).to_string(),
            "the metrics service answered with text nobs cannot read: the reply is not JSON"
        );
    }

    #[test]
    fn version_asks_the_build_info_and_returns_data_version() {
        let stub = Stub::start(&[(
            "GET",
            "/api/v1/status/buildinfo",
            200,
            r#"{"status":"success","data":{"version":"3.1.0","revision":"x"}}"#,
        )]);

        assert_eq!(
            Prometheus::new(stub.url()).version(),
            Ok("3.1.0".to_string())
        );
        assert_eq!(stub.requests().len(), 1);
    }

    #[test]
    fn a_build_info_without_a_version_is_a_body_error() {
        let stub = Stub::start(&[("GET", "/api/v1/status/buildinfo", 200, "{}")]);

        assert!(matches!(
            Prometheus::new(stub.url()).version(),
            Err(Error::Body(_))
        ));
    }
}
