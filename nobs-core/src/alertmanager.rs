use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use serde_json::Value;

use crate::http;
use crate::status::{row, without_login, Service};

const TIMEOUT: Duration = Duration::from_secs(10);
const DASH: &str = "—";

pub struct Alertmanager {
    url: String,
    timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Unreachable { url: String, reason: String },
    Status { url: String, status: u16 },
    Body { url: String, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub labels: BTreeMap<String, String>,
    pub state: String,
    pub silenced: bool,
    pub inhibited: bool,
    pub starts_at: String,
    pub silenced_by: Vec<String>,
    pub annotations: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Silence {
    pub id: String,
    pub state: String,
    pub starts_at: String,
    pub ends_at: String,
    pub matchers: Vec<(String, String)>,
    pub created_by: String,
    pub comment: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = row(Service::Alerts).word;
        match self {
            Error::Unreachable { url, reason } => {
                let url = without_login(url);
                write!(f, "cannot reach the {word} service at {url}: {reason}")
            }
            Error::Status { url, status } => {
                let url = without_login(url);
                write!(f, "the {word} service at {url} answered {status}")
            }
            Error::Body { url, reason } => {
                let url = without_login(url);
                write!(
                    f,
                    "the {word} service at {url} answered with a body nobs cannot read: {reason}"
                )
            }
        }
    }
}

impl Alert {
    pub fn state_word(&self) -> String {
        if self.silenced {
            "silenced".to_string()
        } else if self.inhibited {
            "inhibited".to_string()
        } else {
            match self.state.to_lowercase().as_str() {
                "active" => "firing".to_string(),
                "" => DASH.to_string(),
                other => other.to_string(),
            }
        }
    }
}

impl Alertmanager {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into().trim_end_matches('/').to_string(),
            timeout: TIMEOUT,
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn alerts(&self, silenced: bool, inhibited: bool) -> Result<Vec<Alert>, Error> {
        let body = self.get(&format!(
            "/api/v2/alerts?active=true&silenced={silenced}&inhibited={inhibited}"
        ))?;
        parse_alerts(&body).map_err(|reason| self.body_error(reason))
    }

    pub fn silences(&self) -> Result<Vec<Silence>, Error> {
        let body = self.get("/api/v2/silences")?;
        parse_silences(&body).map_err(|reason| self.body_error(reason))
    }

    pub fn version(&self) -> Result<String, Error> {
        let body = self.get("/api/v2/status")?;
        serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|answer| {
                Some(
                    answer
                        .pointer("/versionInfo/version")?
                        .as_str()?
                        .to_string(),
                )
            })
            .ok_or_else(|| self.body_error("the reply has no versionInfo.version".to_string()))
    }

    pub fn delete_silence(&self, id: &str) -> Result<(), Error> {
        let url = format!("{}/api/v2/silence/{id}", self.url);
        let reply =
            http::read(&url, http::agent(self.timeout).delete(&url).call()).map_err(|error| {
                Error::Unreachable {
                    url: self.url.clone(),
                    reason: http::reason(error, &url),
                }
            })?;
        if reply.status >= 400 {
            return Err(Error::Status {
                url: self.url.clone(),
                status: reply.status,
            });
        }
        Ok(())
    }

    fn get(&self, target: &str) -> Result<String, Error> {
        let url = format!("{}{target}", self.url);
        let reply = http::get(&url, self.timeout).map_err(|error| Error::Unreachable {
            url: self.url.clone(),
            reason: http::reason(error, &url),
        })?;
        if reply.status >= 400 {
            return Err(Error::Status {
                url: self.url.clone(),
                status: reply.status,
            });
        }
        Ok(reply.body)
    }

    fn body_error(&self, reason: String) -> Error {
        Error::Body {
            url: self.url.clone(),
            reason,
        }
    }
}

pub fn parse_alerts(body: &str) -> Result<Vec<Alert>, String> {
    Ok(list(body)?
        .iter()
        .map(|alert| Alert {
            labels: alert["labels"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
                .collect(),
            state: text(&alert["status"]["state"]),
            silenced: has_items(&alert["status"]["silencedBy"]),
            inhibited: has_items(&alert["status"]["inhibitedBy"]),
            starts_at: text(&alert["startsAt"]),
            silenced_by: alert["status"]["silencedBy"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| Some(id.as_str()?.to_string()))
                .collect(),
            annotations: alert["annotations"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
                .collect(),
        })
        .collect())
}

pub fn parse_silences(body: &str) -> Result<Vec<Silence>, String> {
    Ok(list(body)?
        .iter()
        .map(|silence| Silence {
            id: text(&silence["id"]),
            state: text(&silence["status"]["state"]),
            starts_at: text(&silence["startsAt"]),
            ends_at: text(&silence["endsAt"]),
            matchers: silence["matchers"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|matcher| (text(&matcher["name"]), text(&matcher["value"])))
                .collect(),
            created_by: text(&silence["createdBy"]),
            comment: text(&silence["comment"]),
        })
        .collect())
}

fn list(body: &str) -> Result<Vec<Value>, String> {
    match serde_json::from_str(body) {
        Ok(Value::Array(items)) => Ok(items),
        Ok(_) => Err("the reply is not a list".to_string()),
        Err(_) => Err("the reply is not JSON".to_string()),
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn has_items(value: &Value) -> bool {
    value.as_array().is_some_and(|items| !items.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::stub::{Stub, CLOSED_URL};

    const ALERTS_PATH: &str = "/api/v2/alerts?active=true&silenced=true&inhibited=false";
    const ONE_ALERT: &str = r#"[{"labels":{"alertname":"A"},"status":{"state":"active","silencedBy":[],"inhibitedBy":[]},"startsAt":"2026-11-06T10:15:30Z"}]"#;

    #[test]
    fn the_error_texts_hold_the_address_without_its_login() {
        let url = "http://nobs-t-x:nobs-t-not-a-secret@127.0.0.1:1/".to_string();
        let errors = [
            Error::Unreachable {
                url: url.clone(),
                reason: "connection refused".to_string(),
            },
            Error::Status {
                url: url.clone(),
                status: 503,
            },
            Error::Body {
                url,
                reason: "the reply is not a list".to_string(),
            },
        ];

        for error in errors {
            let text = error.to_string();
            assert!(!text.contains("nobs-t-x"), "{text}");
            assert!(!text.contains("nobs-t-not-a-secret"), "{text}");
            assert!(text.contains("127.0.0.1:1"), "{text}");
        }
    }

    fn closed_port_url() -> String {
        CLOSED_URL.to_string()
    }

    fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn parse_alerts_reads_labels_state_start_and_the_silenced_and_inhibited_flags() {
        let body = r#"[
            {"labels":{"alertname":"BgpSessionNotUp","device":"srl1"},"status":{"state":"active","silencedBy":["s1"],"inhibitedBy":[]},"startsAt":"2026-11-06T10:15:30.123Z"},
            {"labels":{"alertname":"InterfaceDown"},"status":{"state":"active","silencedBy":[],"inhibitedBy":["a1"]},"startsAt":"2026-11-06T10:20:00Z"}
        ]"#;
        let alerts = parse_alerts(body).unwrap();
        assert_eq!(
            alerts,
            vec![
                Alert {
                    labels: BTreeMap::from([
                        ("alertname".to_string(), "BgpSessionNotUp".to_string()),
                        ("device".to_string(), "srl1".to_string()),
                    ]),
                    state: "active".to_string(),
                    silenced: true,
                    inhibited: false,
                    starts_at: "2026-11-06T10:15:30.123Z".to_string(),
                    silenced_by: vec!["s1".to_string()],
                    annotations: BTreeMap::new(),
                },
                Alert {
                    labels: BTreeMap::from([(
                        "alertname".to_string(),
                        "InterfaceDown".to_string()
                    )]),
                    state: "active".to_string(),
                    silenced: false,
                    inhibited: true,
                    starts_at: "2026-11-06T10:20:00Z".to_string(),
                    silenced_by: Vec::new(),
                    annotations: BTreeMap::new(),
                },
            ]
        );
    }

    #[test]
    fn a_suppressed_alert_with_silenced_by_is_silenced_and_keeps_its_state() {
        let body = r#"[{"labels":{},"status":{"state":"suppressed","silencedBy":["s1"],"inhibitedBy":[]},"startsAt":"2026-11-06T10:15:30Z"}]"#;
        let alert = &parse_alerts(body).unwrap()[0];
        assert!(alert.silenced);
        assert_eq!(alert.state, "suppressed");
    }

    #[test]
    fn state_word_follows_the_alerts_command_rule() {
        let alert = |state: &str, silenced: bool, inhibited: bool| Alert {
            labels: BTreeMap::new(),
            state: state.to_string(),
            silenced,
            inhibited,
            starts_at: String::new(),
            silenced_by: Vec::new(),
            annotations: BTreeMap::new(),
        };

        assert_eq!(alert("active", true, true).state_word(), "silenced");
        assert_eq!(alert("active", false, true).state_word(), "inhibited");
        assert_eq!(alert("active", false, false).state_word(), "firing");
        assert_eq!(alert("Active", false, false).state_word(), "firing");
        assert_eq!(alert("suppressed", false, false).state_word(), "suppressed");
        assert_eq!(alert("", false, false).state_word(), "—");
    }

    #[test]
    fn parse_alerts_gives_empty_values_for_missing_fields() {
        let alerts = parse_alerts("[{}]").unwrap();
        assert_eq!(
            alerts,
            vec![Alert {
                labels: BTreeMap::new(),
                state: String::new(),
                silenced: false,
                inhibited: false,
                starts_at: String::new(),
                silenced_by: Vec::new(),
                annotations: BTreeMap::new(),
            }]
        );
    }

    #[test]
    fn parse_alerts_reads_the_silencing_ids_and_the_string_annotations() {
        let body = r#"[{"labels":{},"status":{"state":"suppressed","silencedBy":["s1","s2"],"inhibitedBy":[]},"annotations":{"summary":"BGP peer down","count":3},"startsAt":"2026-11-06T10:15:30Z"}]"#;

        let alert = &parse_alerts(body).unwrap()[0];

        assert_eq!(alert.silenced_by, ["s1", "s2"]);
        assert_eq!(
            alert.annotations,
            BTreeMap::from([("summary".to_string(), "BGP peer down".to_string())])
        );
    }

    #[test]
    fn parse_alerts_refuses_a_body_that_is_not_a_list() {
        assert!(parse_alerts(r#"{"alerts":[]}"#).is_err());
        assert!(parse_alerts("not json").is_err());
    }

    #[test]
    fn parse_silences_reads_the_fields_and_gives_matchers_as_pairs() {
        let body = r#"[
            {"id":"0a1b2c3d-4e5f","status":{"state":"active"},"startsAt":"2026-11-06T10:00:00.000Z","endsAt":"2026-11-06T12:00:00.000Z","matchers":[{"name":"alertname","value":"BgpSessionNotUp","isRegex":false},{"name":"device","value":"srl1"}],"createdBy":"alice","comment":"Lab test silence"},
            {}
        ]"#;
        assert_eq!(
            parse_silences(body).unwrap(),
            vec![
                Silence {
                    id: "0a1b2c3d-4e5f".to_string(),
                    state: "active".to_string(),
                    starts_at: "2026-11-06T10:00:00.000Z".to_string(),
                    ends_at: "2026-11-06T12:00:00.000Z".to_string(),
                    matchers: pairs(&[("alertname", "BgpSessionNotUp"), ("device", "srl1")]),
                    created_by: "alice".to_string(),
                    comment: "Lab test silence".to_string(),
                },
                Silence {
                    id: String::new(),
                    state: String::new(),
                    starts_at: String::new(),
                    ends_at: String::new(),
                    matchers: Vec::new(),
                    created_by: String::new(),
                    comment: String::new(),
                },
            ]
        );
    }

    #[test]
    fn parse_silences_refuses_a_body_that_is_not_a_list() {
        assert!(parse_silences(r#"{"silences":[]}"#).is_err());
        assert!(parse_silences("not json").is_err());
    }

    #[test]
    fn new_drops_every_trailing_slash() {
        assert_eq!(
            Alertmanager::new("http://am:9093//").url(),
            "http://am:9093"
        );
    }

    #[test]
    fn new_waits_at_most_10_seconds() {
        assert_eq!(
            Alertmanager::new("http://x").timeout,
            Duration::from_secs(10)
        );
    }

    #[test]
    fn alerts_sends_one_get_with_the_query_and_returns_the_alerts() {
        let stub = Stub::start(&[("GET", ALERTS_PATH, 200, ONE_ALERT)]);

        let alerts = Alertmanager::new(stub.url()).alerts(true, false).unwrap();

        assert_eq!(alerts.len(), 1);
        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].path, ALERTS_PATH);
    }

    #[test]
    fn silences_sends_one_get_and_returns_the_silences() {
        let stub = Stub::start(&[("GET", "/api/v2/silences", 200, r#"[{"id":"s1"}]"#)]);

        let silences = Alertmanager::new(stub.url()).silences().unwrap();

        assert_eq!(silences[0].id, "s1");
        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/api/v2/silences");
    }

    #[test]
    fn delete_silence_sends_one_delete_for_the_id() {
        let stub = Stub::start(&[("DELETE", "/api/v2/silence/abc", 200, "")]);

        assert_eq!(Alertmanager::new(stub.url()).delete_silence("abc"), Ok(()));

        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "DELETE");
        assert_eq!(requests[0].path, "/api/v2/silence/abc");
    }

    #[test]
    fn delete_silence_with_a_status_of_400_or_more_is_a_status_error_with_the_base_url() {
        let stub = Stub::start(&[("DELETE", "/api/v2/silence/abc", 500, "")]);

        assert_eq!(
            Alertmanager::new(stub.url()).delete_silence("abc"),
            Err(Error::Status {
                url: stub.url().to_string(),
                status: 500
            })
        );
    }

    #[test]
    fn a_status_of_400_or_more_is_a_status_error_with_the_base_url() {
        let stub = Stub::start(&[
            ("GET", "/api/v2/silences", 500, "[]"),
            ("GET", ALERTS_PATH, 400, "[]"),
        ]);
        let client = Alertmanager::new(stub.url());

        assert_eq!(
            client.silences(),
            Err(Error::Status {
                url: stub.url().to_string(),
                status: 500
            })
        );
        assert_eq!(
            client.alerts(true, false),
            Err(Error::Status {
                url: stub.url().to_string(),
                status: 400
            })
        );
    }

    #[test]
    fn a_closed_port_is_unreachable_with_a_reason_that_has_no_cannot_reach_prefix() {
        let url = closed_port_url();

        match Alertmanager::new(&url).silences() {
            Err(Error::Unreachable { url: seen, reason }) => {
                assert_eq!(seen, url);
                assert!(!reason.is_empty());
                assert!(!reason.starts_with("cannot reach"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_body_that_is_not_a_list_is_a_body_error_with_the_base_url() {
        let stub = Stub::start(&[
            ("GET", "/api/v2/silences", 200, "not json"),
            ("GET", ALERTS_PATH, 200, "{}"),
        ]);
        let client = Alertmanager::new(stub.url());

        for result in [
            client.silences().map(|_| ()),
            client.alerts(true, false).map(|_| ()),
        ] {
            match result {
                Err(Error::Body { url, reason }) => {
                    assert_eq!(url, stub.url());
                    assert!(!reason.is_empty());
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn the_errors_display_as_the_texts_the_command_prints() {
        let url = "http://am:9093".to_string();
        assert_eq!(
            Error::Unreachable {
                url: url.clone(),
                reason: "connection refused".to_string()
            }
            .to_string(),
            "cannot reach the alerts service at http://am:9093: connection refused"
        );
        assert_eq!(
            Error::Status {
                url: url.clone(),
                status: 503
            }
            .to_string(),
            "the alerts service at http://am:9093 answered 503"
        );
        assert_eq!(
            Error::Body {
                url,
                reason: "the reply is not a list".to_string()
            }
            .to_string(),
            "the alerts service at http://am:9093 answered with a body nobs cannot read: the reply is not a list"
        );
    }

    #[test]
    fn version_asks_the_status_and_returns_version_info_version() {
        let stub = Stub::start(&[(
            "GET",
            "/api/v2/status",
            200,
            r#"{"cluster":{},"versionInfo":{"version":"0.28.0","branch":"x"}}"#,
        )]);

        assert_eq!(
            Alertmanager::new(stub.url()).version(),
            Ok("0.28.0".to_string())
        );
        assert_eq!(stub.requests().len(), 1);
    }

    #[test]
    fn a_status_without_a_version_is_a_body_error() {
        let stub = Stub::start(&[("GET", "/api/v2/status", 200, "{}")]);

        assert!(matches!(
            Alertmanager::new(stub.url()).version(),
            Err(Error::Body { .. })
        ));
    }
}
