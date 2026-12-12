#![allow(dead_code)]

use crate::stub::Stub;

pub const SCHEMA_LOAD: &str = "/api/schema/load?branch=main";
pub const SCHEMA: &str = "/api/schema?branch=main";
pub const GRAPHQL: &str = "/graphql/main";
pub const APPLIED: &str = r#"{"schema_updated":true}"#;
pub const KINDS_FOUND: &str = r#"{"nodes":[{"namespace":"Workshop","name":"Device"},{"namespace":"Workshop","name":"Interface"},{"namespace":"Workshop","name":"BgpSession"}]}"#;

pub fn infrahub(graphql: &[String]) -> Stub {
    let mut routes = vec![
        ("POST", SCHEMA_LOAD, 200, APPLIED),
        ("GET", SCHEMA, 200, KINDS_FOUND),
    ];
    routes.extend(
        graphql
            .iter()
            .map(|answer| ("POST", GRAPHQL, 200, answer.as_str())),
    );
    Stub::start(&routes)
}

pub fn requests(stub: &Stub) -> Vec<String> {
    stub.requests()
        .iter()
        .map(|request| format!("{} {}", request.method, request.path))
        .collect()
}

pub fn healthy_stub() -> Stub {
    Stub::start(&[
        ("GET", "/api/health", 200, ""),
        ("GET", "/-/ready", 200, ""),
        ("GET", "/ready", 200, ""),
        ("GET", "/health", 200, ""),
    ])
}
