#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::Parser;
use nobs_cli::Cli;

pub fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/env-one")
}

pub fn fixture_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures")
        .join(relative)
}

pub fn compose_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/one-service/docker-compose.yml")
}

pub fn topology_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/srlinux-two-node/lab.clab.yml")
}

pub fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

// Port 1 lies below every ephemeral range, so no test listener's bind(":0") can be given it.
pub const CLOSED_PORT: u16 = 1;

pub fn closed_port_url() -> String {
    format!("http://127.0.0.1:{CLOSED_PORT}")
}

pub fn path_with(dir: &Path) -> OsString {
    let mut paths = vec![dir.to_path_buf()];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    std::env::join_paths(paths).unwrap()
}

pub fn enter(dir: &Path) -> PathBuf {
    std::env::remove_var("NOBS_ENVIRONMENT");
    std::env::set_current_dir(dir).unwrap();
    std::env::current_dir().unwrap()
}

pub fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(args[..1].iter().chain(&["--yes"]).chain(&args[1..])).unwrap()
}

pub fn words(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

pub fn cells(line: &str) -> Vec<&str> {
    line.split("  ")
        .map(str::trim)
        .filter(|cell| !cell.is_empty())
        .collect()
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

pub fn rfc3339(seconds: i64) -> String {
    let days = seconds.div_euclid(86400) + 719_468;
    let rest = seconds.rem_euclid(86400);
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

pub fn filter_answer(kind: &str, id: Option<&str>, maintenance: bool) -> String {
    match id {
        Some(id) => format!(
            r#"{{"data":{{"{kind}":{{"count":1,"edges":[{{"node":{{"id":"{id}","maintenance":{{"value":{maintenance}}}}}}}]}}}}}}"#
        ),
        None => format!(r#"{{"data":{{"{kind}":{{"count":0,"edges":[]}}}}}}"#),
    }
}

pub fn mutation_answer(operation: &str, id: &str) -> String {
    format!(r#"{{"data":{{"{operation}":{{"ok":true,"object":{{"id":"{id}"}}}}}}}}"#)
}
