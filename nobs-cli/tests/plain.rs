#[path = "support/common.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::{closed_port_url, copy_tree, fixture, stderr, stdout};

const SETTINGS: [&str; 9] = [
    "METRICS_URL",
    "LOGS_URL",
    "ALERTS_URL",
    "INFRAHUB_ADDRESS",
    "PREFECT_API_URL",
    "SONDA_SERVER_URL",
    "GRAFANA_URL",
    "WEBHOOK_URL",
    "SONDA_LOKI_SINK_URL",
];

const CLEARED: [&str; 6] = [
    "NOBS_ENVIRONMENT",
    "PROMETHEUS_URL",
    "LOKI_URL",
    "ALERTMANAGER_URL",
    "SONDA_API_KEY",
    "SONDA_PROM_REMOTE_WRITE_URL",
];

const COMMANDS: [&[&str]; 27] = [
    &["up"],
    &["up", "--build", "grafana"],
    &["down"],
    &["destroy"],
    &["restart"],
    &["restart", "grafana"],
    &["ps", "grafana"],
    &["logs", "--no-follow", "--tail", "5"],
    &["exec", "grafana", "id"],
    &["build", "webhook"],
    &["status"],
    &["alerts"],
    &["silences"],
    &["devices"],
    &["maintenance", "-d", "srl1", "--state"],
    &["flap-interface"],
    &["incident"],
    &["scenarios"],
    &["sot", "load"],
    &["sot", "schema", "infrahub/schema.yml"],
    &["workshop", "rca"],
    &["workshop", "evidence", "srl1", "10.1.99.2"],
    &["workshop", "cycle", "srl1", "10.1.99.2"],
    &["workshop", "page"],
    &["workshop", "try-it"],
    &["workshop", "reset"],
    &["workshop", "preflight"],
];

struct Copy(PathBuf);

impl Copy {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-plain-{name}"));
        let _ = fs::remove_dir_all(&root);
        copy_tree(&fixture(), &root.join("nobs-t-one"));
        fs::create_dir_all(root.join("bin")).unwrap();
        let copy = Self(root.canonicalize().unwrap());
        fs::write(copy.dir().join(".env"), "NOBS_T_PLAIN=1\n").unwrap();
        copy
    }

    fn dir(&self) -> PathBuf {
        self.0.join("nobs-t-one")
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn nobs(copy: &Copy, folder: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nobs"));
    command
        .args(args)
        .current_dir(folder)
        .env("PATH", copy.0.join("bin"))
        .env("PREFLIGHT_OUT_DIR", copy.0.join("out"));
    // Without a token the check of the workshop stops at once instead of waiting for services.
    match args.last() {
        Some(&"preflight") => command.env_remove("INFRAHUB_API_TOKEN"),
        _ => command.env("INFRAHUB_API_TOKEN", "nobs-t-token"),
    };
    for name in SETTINGS {
        command.env(name, closed_port_url());
    }
    for name in CLEARED {
        command.env_remove(name);
    }
    command.output().unwrap()
}

#[test]
fn every_plain_command_runs_the_same_code_from_here_and_with_environment() {
    let copy = Copy::new("same");
    for command in COMMANDS {
        let here = nobs(&copy, &copy.dir(), command);
        assert!(
            !here.stdout.is_empty() || !here.stderr.is_empty(),
            "{command:?} printed nothing"
        );

        let dir = copy.dir().display().to_string();
        let given: Vec<&str> = ["-e", dir.as_str()]
            .iter()
            .chain(command)
            .copied()
            .collect();
        let elsewhere = nobs(&copy, &copy.0, &given);

        assert_eq!(
            elsewhere.status.code(),
            here.status.code(),
            "{command:?} -e\n{}",
            stderr(&elsewhere)
        );
        assert_eq!(stdout(&elsewhere), stdout(&here), "{command:?} -e");
        assert_eq!(stderr(&elsewhere), stderr(&here), "{command:?} -e");
    }
}
