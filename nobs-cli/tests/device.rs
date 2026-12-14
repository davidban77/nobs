#[path = "support/common.rs"]
mod common;
#[path = "support/device_lab.rs"]
mod device_lab;

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use common::{fixture_path, stderr};
use device_lab::{assert_fails_with, Lab, TEST_PASSWORD};
use nobs_core::device::{self, Error};

fn nobs(here: &Path, args: &[&str], user: Option<&str>, password: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nobs"));
    command.arg("--yes");
    command
        .args(args)
        .current_dir(here)
        .env_remove("NOBS_ENVIRONMENT");
    for (name, value) in [
        ("NETWORK_AGENT_USER", user),
        ("NETWORK_AGENT_PASSWORD", password),
    ] {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command.output().unwrap()
}

fn with_credentials(here: &Path, args: &[&str]) -> Output {
    nobs(here, args, Some("admin"), Some(TEST_PASSWORD))
}

fn both(name: &str) -> [Vec<&str>; 2] {
    [
        vec!["device", "fetch", name],
        vec!["device", "run", name, "show version"],
    ]
}

fn three(name: &str) -> [Vec<&str>; 3] {
    let [fetch, run] = both(name);
    [fetch, run, vec!["device", "shell", name]]
}

fn four(name: &str) -> [Vec<&str>; 4] {
    let [fetch, run, shell] = three(name);
    [fetch, run, shell, vec!["device", "check"]]
}

fn in_dir<'a>(dir: &'a Path, args: &[&'a str]) -> Vec<&'a str> {
    let mut line = vec!["--environment", dir.to_str().unwrap()];
    line.extend(args);
    line
}

#[test]
fn outside_a_lab_the_device_commands_exit_1_with_the_locate_line() {
    let made = Lab::new("device-no-lab");
    let bare = made.0.clone();
    fs::create_dir_all(bare.join("containerlab")).unwrap();
    for args in four("nobs-t-srl1") {
        assert_fails_with(
            &with_credentials(&bare, &args),
            "nobs: no environment found from here",
        );
        assert_fails_with(
            &with_credentials(&bare, &in_dir(&bare, &args)),
            &format!("nobs: no environment at {}", bare.display()),
        );
    }
}

#[test]
fn in_an_environment_without_a_topology_the_device_commands_exit_1_with_the_environment_line() {
    let env_one = fixture_path("env-one");
    for args in four("nobs-t-srl1") {
        assert_fails_with(
            &with_credentials(&env_one, &in_dir(&env_one, &args)),
            &format!(
                "nobs: device commands need a lab with containerlab nodes; {} is an environment with a nobs.toml and no topology",
                env_one.display()
            ),
        );
    }
}

#[test]
fn a_missing_topology_or_a_text_that_is_not_one_exits_1_with_the_topology_line() {
    let made = Lab::new("device-topology");
    let lab = made.0.clone();
    made.write("docker-compose.yml", "");
    let topology = lab.join("containerlab/lab.clab.yml");
    for args in both("nobs-t-srl1") {
        assert_fails_with(
            &with_credentials(&lab, &in_dir(&lab, &args)),
            &format!("nobs: topology file not found: {}", topology.display()),
        );
    }

    made.write("containerlab/lab.clab.yml", "name: nobs-t-dev\n");
    for args in both("nobs-t-srl1") {
        let output = with_credentials(&lab, &in_dir(&lab, &args));
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        let line = format!("nobs: cannot read topology file: {}: ", topology.display());
        assert!(stderr.starts_with(&line), "{stderr}");
        assert!(output.stdout.is_empty());
        assert!(!stderr.contains(TEST_PASSWORD));
    }
}

#[test]
fn a_name_the_topology_does_not_hold_exits_1_naming_the_topology_file() {
    let lab = fixture_path("device-lab");
    let topology = lab.join("containerlab/lab.clab.yml");
    for args in both("nobs-t-srl9") {
        assert_fails_with(
            &with_credentials(&lab, &in_dir(&lab, &args)),
            &format!(
                "nobs: ssh nobs-t-srl9: not a node of {}",
                topology.display()
            ),
        );
    }
}

#[test]
fn a_kind_without_a_driver_exits_1_naming_the_kind() {
    let lab = fixture_path("device-lab");
    for args in both("nobs-t-ceos1") {
        assert_fails_with(
            &with_credentials(&lab, &in_dir(&lab, &args)),
            "nobs: ssh nobs-t-ceos1: no driver for the kind ceos yet",
        );
    }
}

#[test]
fn a_missing_or_blank_credential_exits_1_naming_both_variables_and_the_places() {
    let lab = fixture_path("device-lab");
    for (user, password) in [
        (None, Some(TEST_PASSWORD)),
        (Some("admin"), None),
        (Some(""), Some(TEST_PASSWORD)),
        (Some("admin"), Some("  ")),
    ] {
        for args in both("nobs-t-srl1") {
            assert_fails_with(
                &nobs(&lab, &in_dir(&lab, &args), user, password),
                "nobs: ssh nobs-t-srl1: set NETWORK_AGENT_USER and NETWORK_AGENT_PASSWORD in the environment's .env file or in the shell",
            );
        }
    }
}

#[test]
fn a_device_error_is_the_error_line_of_nobs_core() {
    let lab = fixture_path("device-lab");
    let topology = lab.join("containerlab/lab.clab.yml");
    for (name, error, user) in [
        ("nobs-t-srl9", Error::NotANode(topology), Some("nobs-t-x")),
        (
            "nobs-t-ceos1",
            Error::NoDriver("ceos".to_string()),
            Some("nobs-t-x"),
        ),
        ("nobs-t-srl1", Error::MissingCredentials, None),
    ] {
        assert_fails_with(
            &nobs(
                &lab,
                &in_dir(&lab, &["device", "fetch", name]),
                user,
                Some(TEST_PASSWORD),
            ),
            &device::error_line(name, &error),
        );
    }
}

fn device_lab_with_env(name: &str, env: &str) -> Lab {
    let lab = Lab::new(name);
    for file in ["nobs.toml", "containerlab/lab.clab.yml"] {
        lab.write(
            file,
            &fs::read_to_string(fixture_path(&format!("device-lab/{file}"))).unwrap(),
        );
    }
    lab.write(".env", env);
    lab
}

#[test]
fn a_dot_env_user_of_only_spaces_in_quotes_is_missing_and_opens_no_connection() {
    let made = device_lab_with_env(
        "device-login-spaces",
        &format!("NETWORK_AGENT_USER=\"  \"\nNETWORK_AGENT_PASSWORD={TEST_PASSWORD}\n"),
    );
    let lab = made.0.clone();

    for args in both("nobs-t-srl1") {
        let output = nobs(&lab, &in_dir(&lab, &args), None, None);

        assert_fails_with(
            &output,
            &device::error_line("nobs-t-srl1", &Error::MissingCredentials),
        );
        assert!(!stderr(&output).contains("cannot reach"));
    }
}

#[test]
fn a_shell_user_of_only_spaces_falls_to_the_dot_env_user() {
    let made = device_lab_with_env(
        "device-login-shell-spaces",
        &format!("NETWORK_AGENT_USER=nobs-t-x\nNETWORK_AGENT_PASSWORD={TEST_PASSWORD}\n"),
    );
    let lab = made.0.clone();
    let missing = format!(
        "{}\n",
        device::error_line("nobs-t-srl1", &Error::MissingCredentials)
    );

    for args in both("nobs-t-srl1") {
        let output = nobs(&lab, &in_dir(&lab, &args), Some("   "), None);
        let stderr = stderr(&output);

        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.starts_with("nobs: ssh nobs-t-srl1: "), "{stderr}");
        assert_ne!(stderr, missing);
        assert!(output.stdout.is_empty());
        assert!(!stderr.contains(TEST_PASSWORD));
    }
}

#[test]
fn the_shell_without_a_terminal_exits_1_with_its_line_and_opens_no_connection() {
    let lab = fixture_path("device-lab");
    assert_fails_with(
        &with_credentials(&lab, &in_dir(&lab, &["device", "shell", "nobs-t-srl1"])),
        "nobs: the shell needs a terminal",
    );
}

#[test]
fn a_check_of_a_lab_with_no_nodes_exits_0_and_prints_nothing() {
    let made = Lab::new("device-check-empty");
    let lab = made.0.clone();
    made.write(
        "nobs.toml",
        "[sot]\nbackend = \"file\"\npath = \"containerlab/lab.clab.yml\"\n",
    );
    made.write(
        "containerlab/lab.clab.yml",
        "name: nobs-t-dev\ntopology:\n  nodes: {}\n",
    );

    let output = with_credentials(&lab, &in_dir(&lab, &["device", "check"]));

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(output.stdout.is_empty());
    assert_eq!(stderr(&output), "");
}

#[test]
fn check_save_with_no_folder_is_a_usage_error_with_exit_2() {
    let lab = fixture_path("device-lab");
    let output = with_credentials(&lab, &in_dir(&lab, &["device", "check", "--save"]));
    let stderr = stderr(&output);

    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.starts_with("error: a value is required for '--save <FOLDER>'"),
        "{stderr}"
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn device_alone_or_a_missing_argument_is_a_usage_error_with_exit_2() {
    let lab = fixture_path("device-lab");
    for args in [
        &["device"][..],
        &["device", "fetch"][..],
        &["device", "run"][..],
        &["device", "run", "nobs-t-srl1"][..],
        &["device", "shell"][..],
    ] {
        let output = with_credentials(&lab, &in_dir(&lab, args));
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains("Usage: nobs device"), "{args:?}: {stderr}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(!stderr.contains(TEST_PASSWORD));
    }
}
