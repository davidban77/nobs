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

const PAIRS: [(&[&str], &[&str]); 27] = [
    (&["up"], &["up"]),
    (&["up", "--build", "grafana"], &["up", "--build", "grafana"]),
    (&["down"], &["down"]),
    (&["destroy"], &["destroy"]),
    (&["restart"], &["restart"]),
    (&["restart", "grafana"], &["restart", "grafana"]),
    (&["ps", "grafana"], &["ps", "grafana"]),
    (
        &["logs", "--no-follow", "--tail", "5"],
        &["logs", "--no-follow", "--tail", "5"],
    ),
    (&["exec", "grafana", "id"], &["exec", "grafana", "id"]),
    (&["build", "webhook"], &["build", "webhook"]),
    (&["status"], &["status"]),
    (&["alerts"], &["alerts"]),
    (&["silences"], &["silences"]),
    (&["devices"], &["devices"]),
    (
        &["maintenance", "-d", "srl1", "--state"],
        &["maintenance", "-d", "srl1", "--state"],
    ),
    (&["flap-interface"], &["flap-interface"]),
    (&["incident"], &["incident"]),
    (&["scenarios"], &["scenarios"]),
    (&["load-infrahub"], &["sot", "load"]),
    (
        &["schema", "load", "infrahub/schema.yml"],
        &["sot", "schema", "infrahub/schema.yml"],
    ),
    (&["rca"], &["workshop", "rca"]),
    (
        &["evidence", "srl1", "10.1.99.2"],
        &["workshop", "evidence", "srl1", "10.1.99.2"],
    ),
    (
        &["cycle", "srl1", "10.1.99.2"],
        &["workshop", "cycle", "srl1", "10.1.99.2"],
    ),
    (&["page"], &["workshop", "page"]),
    (&["try-it"], &["workshop", "try-it"]),
    (&["reset"], &["workshop", "reset"]),
    (&["preflight"], &["workshop", "preflight"]),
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
fn every_plain_command_runs_the_same_code_as_its_old_form() {
    let copy = Copy::new("same");
    for (old, new) in PAIRS {
        let named: Vec<&str> = ["nobs-t-one"].iter().chain(old).copied().collect();
        let before = nobs(&copy, &copy.dir(), &named);
        assert!(
            !before.stdout.is_empty() || !before.stderr.is_empty(),
            "{old:?} printed nothing"
        );

        let after = nobs(&copy, &copy.dir(), new);
        let dir = copy.dir().display().to_string();
        let given: Vec<&str> = ["-e", dir.as_str()].iter().chain(new).copied().collect();
        let elsewhere = nobs(&copy, &copy.0, &given);

        for (form, output) in [("plain", &after), ("-e", &elsewhere)] {
            assert_eq!(
                output.status.code(),
                before.status.code(),
                "{new:?} {form}\n{}",
                stderr(output)
            );
            assert_eq!(stdout(output), stdout(&before), "{new:?} {form}");
            assert_eq!(stderr(output), stderr(&before), "{new:?} {form}");
        }
    }
}
