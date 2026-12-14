#[path = "support/common.rs"]
mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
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

fn fake_docker(copy: &Copy, build_exit: i32) {
    let script = copy.0.join("bin").join("docker");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\ncase \" $* \" in *\" build \"*) echo 'step one'; echo 'step two'; echo 'step three' >&2; exit {build_exit} ;; esac\nexit 0\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_build_log_is_folded_to_a_count_unless_verbose() {
    let copy = Copy::new("build-fold");
    fake_docker(&copy, 0);

    for command in [&["build"][..], &["docker", "build"]] {
        let folded = nobs(&copy, &copy.dir(), command);
        assert_eq!(folded.status.code(), Some(0), "{}", stderr(&folded));
        assert_eq!(
            stdout(&folded),
            "building the images; nobs --verbose shows the build log\nbuild done; 3 lines of build log folded\n",
            "{command:?}"
        );
        assert!(!stderr(&folded).contains("step three"), "{command:?}");

        let shown = nobs(&copy, &copy.dir(), &[&["--verbose"], command].concat());
        assert_eq!(shown.status.code(), Some(0), "{}", stderr(&shown));
        assert_eq!(stdout(&shown), "step one\nstep two\n", "{command:?}");
        assert_eq!(stderr(&shown), "step three\n", "{command:?}");
    }
}

#[test]
fn restart_folds_its_build_log_too() {
    let copy = Copy::new("restart-fold");
    fake_docker(&copy, 0);

    let output = nobs(&copy, &copy.dir(), &["--yes", "restart"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(
        stdout(&output).starts_with(
            "building the images; nobs --verbose shows the build log\nbuild done; 3 lines of build log folded\n"
        ),
        "{}",
        stdout(&output)
    );
    assert!(!stderr(&output).contains("step three"));
}

#[test]
fn a_failed_build_shows_its_whole_log_without_verbose() {
    let copy = Copy::new("build-fail");
    fake_docker(&copy, 4);

    let output = nobs(&copy, &copy.dir(), &["build"]);

    assert_eq!(output.status.code(), Some(4));
    assert_eq!(
        stdout(&output),
        "building the images; nobs --verbose shows the build log\nstep one\nstep two\n"
    );
    assert_eq!(stderr(&output), "step three\n");
}
