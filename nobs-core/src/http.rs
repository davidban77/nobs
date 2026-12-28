use std::time::Duration;

use ureq::{Agent, Body};

use crate::status::without_login;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

pub fn agent(timeout: Duration) -> Agent {
    let config = Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .build();
    Agent::new_with_config(config)
}

pub fn read(
    url: &str,
    sent: Result<ureq::http::Response<Body>, ureq::Error>,
) -> Result<Reply, String> {
    sent.and_then(|mut response| {
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_string()?;
        Ok(Reply { status, body })
    })
    .map_err(|error| {
        let shown = without_login(url);
        let delimiters = |text: &str| text.matches(['/', '?', '#']).count();
        let error = if delimiters(url) > delimiters(&shown) {
            "the address cannot be read".to_string()
        } else {
            let printed = url.split('#').next().unwrap_or(url);
            error.to_string().replace(printed, &without_login(printed))
        };
        format!("cannot reach {shown}: {error}")
    })
}

pub fn reason(error: String, url: &str) -> String {
    match error.strip_prefix(&format!("cannot reach {}: ", without_login(url))) {
        Some(rest) => rest.to_string(),
        None => error,
    }
}

pub fn get(url: &str, timeout: Duration) -> Result<Reply, String> {
    read(url, agent(timeout).get(url).call())
}

#[cfg(test)]
#[path = "../../tests/support/stub.rs"]
pub(crate) mod stub;

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::stub::{Stub, CLOSED_URL};
    use super::*;

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn an_error_of_read_holds_the_address_without_its_login() {
        let url = "http://nobs-t-x:nobs-t-not-a-secret@127.0.0.1:1/";

        let error = get(url, WAIT).unwrap_err();

        assert!(!error.contains("nobs-t-x"), "{error}");
        assert!(!error.contains("nobs-t-not-a-secret"), "{error}");
        assert!(error.contains("127.0.0.1:1"), "{error}");
    }

    #[test]
    fn reason_drops_the_prefix_of_an_error_for_an_address_with_a_login() {
        let url = "http://nobs-t-x:nobs-t-not-a-secret@127.0.0.1:1/";

        let reason = reason(get(url, WAIT).unwrap_err(), url);

        assert!(!reason.starts_with("cannot reach"), "{reason}");
        assert!(!reason.contains("nobs-t-not-a-secret"), "{reason}");
    }

    #[test]
    fn the_http_library_error_text_can_hold_the_login_and_read_removes_it() {
        let url = "//nobs-t-x:nobs-t-not-a-secret@127.0.0.1:1/";
        let library = agent(WAIT).get(url).call().unwrap_err().to_string();
        assert!(library.contains("nobs-t-not-a-secret"), "{library}");

        let error = get(url, WAIT).unwrap_err();

        assert!(!error.contains("nobs-t-x"), "{error}");
        assert!(!error.contains("nobs-t-not-a-secret"), "{error}");
        assert!(error.contains("127.0.0.1:1"), "{error}");
    }

    #[test]
    fn an_error_of_read_holds_no_part_of_a_login_with_a_raw_delimiter() {
        let mut seen = Vec::new();
        for scheme in ["http://", "//", ""] {
            for delimiter in ['/', '?', '#'] {
                let url = format!("{scheme}nobs-t-x:nobs:t-not{delimiter}-a-secret@127.0.0.1:1/");
                let refused = url.parse::<ureq::http::Uri>().is_err();
                assert!(refused || scheme == "//", "{url}");
                let library = agent(WAIT).get(&url).call().unwrap_err().to_string();
                let error = get(&url, WAIT).unwrap_err();
                seen.push((url, library, error));
            }
        }
        for (_, _, error) in &seen {
            for part in ["nobs-t-x", "nobs:t-not", "-a-secret"] {
                assert!(!error.contains(part), "{seen:#?}");
            }
            assert!(error.contains("127.0.0.1:1"), "{seen:#?}");
        }
    }

    #[test]
    fn an_error_of_read_holds_no_login_when_a_hash_or_a_question_mark_follows_the_host() {
        let seen = ["/#x", "#x", "/?x"].map(|end| {
            let url = format!("//nobs-t-x:nobs-t-not-a-secret@127.0.0.1:1{end}");
            get(&url, WAIT).unwrap_err()
        });
        for error in &seen {
            assert!(!error.contains("nobs-t-x"), "{seen:#?}");
            assert!(!error.contains("nobs-t-not-a-secret"), "{seen:#?}");
            assert!(error.contains("127.0.0.1:1"), "{seen:#?}");
            assert!(!error.contains("the address cannot be read"), "{seen:#?}");
        }
    }

    #[test]
    fn a_failed_call_to_a_login_read_as_a_host_shows_no_part_of_the_login() {
        let url = "http://nobs-t-x:12/nobs-t-not-a-secret@127.0.0.1";
        let failures = [
            ureq::Error::HostNotFound,
            ureq::Error::ConnectionFailed,
            ureq::Error::BadUri("nobs-t-x:12".to_string()),
        ];
        for failure in failures {
            assert_eq!(
                read(url, Err(failure)),
                Err("cannot reach http://127.0.0.1: the address cannot be read".to_string())
            );
        }
    }

    #[test]
    fn a_failed_call_to_a_login_without_a_raw_delimiter_keeps_the_reason() {
        let url = "http://nobs-t-x:nobs-t-not-a-secret@127.0.0.1/x";

        assert_eq!(
            read(url, Err(ureq::Error::HostNotFound)),
            Err("cannot reach http://127.0.0.1/x: host not found".to_string())
        );
    }

    #[test]
    fn get_returns_the_status_of_a_200_reply() {
        let stub = Stub::start(&[("GET", "/up", 200, "ready")]);
        assert_eq!(
            get(&format!("{}/up", stub.url()), WAIT),
            Ok(Reply {
                status: 200,
                body: "ready".to_string()
            })
        );
    }

    #[test]
    fn get_returns_a_status_of_400_or_more_as_a_reply_not_an_error() {
        let stub = Stub::start(&[("GET", "/up", 503, "down")]);
        assert_eq!(
            get(&format!("{}/up", stub.url()), WAIT),
            Ok(Reply {
                status: 503,
                body: "down".to_string()
            })
        );
    }

    #[test]
    fn get_sends_a_get_for_the_path_it_was_given() {
        let stub = Stub::start(&[]);
        get(&format!("{}/a/b?c=1", stub.url()), WAIT).unwrap();

        let requests = stub.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].path, "/a/b?c=1");
    }

    #[test]
    fn get_on_a_closed_port_is_an_error_that_starts_with_cannot_reach() {
        let url = format!("{CLOSED_URL}/up");

        let error = get(&url, WAIT).unwrap_err();

        assert!(
            error.starts_with(&format!("cannot reach {url}: ")),
            "{error}"
        );
    }

    #[test]
    fn get_gives_up_on_a_silent_server_after_the_timeout_it_was_given() {
        let stub = Stub::start_silent(Duration::from_secs(20));
        let started = Instant::now();

        let error = get(stub.url(), Duration::from_millis(300)).unwrap_err();

        assert!(error.starts_with("cannot reach "), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
    }
}
