use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use nobs_core::actions::{Kind, ACTIONS};

const EXAMPLES: &[(&str, &[&str], &str)] = &[
    ("up", &["up"], "every service"),
    ("down", &["down"], "every service"),
    ("destroy", &["destroy"], "every service"),
    ("destroy", &["docker", "destroy", "grafana"], "grafana"),
    ("build", &["build", "grafana"], "grafana"),
    ("build", &["docker", "build", "grafana"], "grafana"),
    ("reset", &["workshop", "reset"], "the workshop"),
    (
        "workshop-preflight",
        &["workshop", "preflight"],
        "the workshop",
    ),
    ("setup", &["setup"], "the .env file"),
    ("restart", &["restart", "grafana"], "grafana"),
    ("restart", &["docker", "restart", "grafana"], "grafana"),
    ("start", &["docker", "start", "grafana"], "grafana"),
    ("stop", &["docker", "stop", "grafana"], "grafana"),
    ("pull", &["docker", "pull", "grafana"], "grafana"),
    ("remove", &["docker", "rm", "grafana"], "grafana"),
    ("update", &["docker", "update", "grafana"], "grafana"),
    ("debug", &["docker", "debug", "grafana"], "grafana"),
    (
        "network",
        &["docker", "network", "create", "--name", "nobs-t-net"],
        "nobs-t-net",
    ),
    ("exec", &["exec", "grafana"], "grafana"),
    ("exec", &["docker", "exec", "grafana"], "grafana"),
    (
        "maintenance",
        &["maintenance", "-d", "nobs-t-srl1", "--state"],
        "nobs-t-srl1",
    ),
    (
        "run",
        &["device", "run", "nobs-t-srl1", "show version"],
        "nobs-t-srl1",
    ),
    ("push", &["device", "push", "nobs-t-srl1"], "to nobs-t-srl1"),
    ("shell", &["device", "shell", "nobs-t-srl1"], "nobs-t-srl1"),
    (
        "flap",
        &["device", "flap", "nobs-t-srl1", "ethernet-1/1"],
        "ethernet-1/1 on nobs-t-srl1",
    ),
    (
        "flap",
        &["flap-interface", "-d", "nobs-t-srl1", "-i", "ethernet-1/1"],
        "ethernet-1/1 on nobs-t-srl1",
    ),
    (
        "incident",
        &["incident", "-d", "nobs-t-srl1"],
        "nobs-t-srl1",
    ),
    (
        "scenario-load",
        &["sonda", "load", "nobs-t-scenario.yml"],
        "nobs-t-scenario.yml",
    ),
    (
        "scenario-delete",
        &["sonda", "delete", "nobs-t-id"],
        "nobs-t-id",
    ),
    (
        "event",
        &["sonda", "event", "nobs-t-event.yml"],
        "nobs-t-event.yml",
    ),
    ("sot-load", &["sot", "load"], "the lab variables"),
    ("sot-schema", &["sot", "schema"], "a schema"),
    ("nautobot-load", &["utils", "load-nautobot"], "the lab"),
    ("nautobot-delete", &["utils", "delete-nautobot"], "the lab"),
    ("try-it", &["workshop", "try-it"], "the workshop"),
    (
        "cycle",
        &["workshop", "cycle", "nobs-t-srl1", "10.0.0.2"],
        "nobs-t-srl1 and 10.0.0.2",
    ),
    ("lab-deploy", &["lab", "deploy", "-s", "ch1"], "chapter ch1"),
    (
        "lab-destroy",
        &["lab", "destroy", "-s", "ch1"],
        "chapter ch1",
    ),
    ("lab-purge", &["lab", "purge"], "every scenario"),
    (
        "lab-prepare",
        &["lab", "prepare", "-s", "ch1"],
        "chapter ch1",
    ),
    ("lab-update", &["lab", "update", "grafana"], "grafana"),
    ("lab-rebuild", &["lab", "rebuild", "grafana"], "grafana"),
    ("project-deploy", &["project", "deploy"], "the topology"),
    (
        "project-render",
        &["project", "render"],
        "the containerlab files",
    ),
    (
        "containerlab-deploy",
        &["containerlab", "deploy"],
        "the topology",
    ),
    (
        "containerlab-destroy",
        &["containerlab", "destroy"],
        "the topology",
    ),
];

const PROGRAMS: &[&str] = &["docker", "containerlab", "sudo", "clab", "ssh"];

const URLS: &[&str] = &[
    "METRICS_URL",
    "PROMETHEUS_URL",
    "LOGS_URL",
    "LOKI_URL",
    "ALERTS_URL",
    "ALERTMANAGER_URL",
    "INFRAHUB_ADDRESS",
    "PREFECT_API_URL",
    "SONDA_SERVER_URL",
    "GRAFANA_URL",
    "NAUTOBOT_URL",
    "WEBHOOK_URL",
];

struct Lab {
    dir: PathBuf,
    listener: TcpListener,
}

impl Lab {
    fn new(name: &str, actions: &str) -> Lab {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("rule-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bin")).unwrap();
        let block = if actions.is_empty() {
            String::new()
        } else {
            format!("[actions]\n{actions}\n")
        };
        fs::write(
            dir.join("nobs.toml"),
            format!("[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n{block}"),
        )
        .unwrap();
        for program in PROGRAMS {
            let path = dir.join("bin").join(program);
            let calls = dir.join("calls");
            fs::write(
                &path,
                format!(
                    "#!/bin/sh\necho \"{program} $*\" >> '{}'\n",
                    calls.display()
                ),
            )
            .unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        Lab { dir, listener }
    }

    fn nobs(&self, args: &[&str]) -> Output {
        let url = format!("http://{}", self.listener.local_addr().unwrap());
        let mut command = Command::new(env!("CARGO_BIN_EXE_nobs"));
        command
            .args(args)
            .current_dir(&self.dir)
            .env_remove("NOBS_ENVIRONMENT")
            .env("PATH", self.dir.join("bin"));
        for name in URLS {
            command.env(name, &url);
        }
        command.output().unwrap()
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.dir.join("calls")).unwrap_or_default()
    }

    fn requested(&self) -> bool {
        self.listener.accept().is_ok()
    }

    fn place(&self) -> String {
        self.dir.file_name().unwrap().to_string_lossy().into_owned()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_nothing_ran(lab: &Lab, args: &[&str]) {
    assert_eq!(lab.calls(), "", "{args:?}");
    assert!(!lab.requested(), "{args:?}");
}

#[test]
fn every_command_path_of_a_write_action_has_an_example() {
    let missing: Vec<String> = ACTIONS
        .iter()
        .filter(|action| action.kind == Kind::Write)
        .flat_map(|action| action.commands.iter().map(move |path| (action.name, path)))
        .filter(|(name, path)| {
            !EXAMPLES
                .iter()
                .any(|(example, args, _)| example == name && command_path(name, args) == **path)
        })
        .map(|(name, path)| format!("{name}: {}", path.join(" ")))
        .collect();
    assert_eq!(missing, Vec::<String>::new());
}

fn command_path(name: &str, args: &[&str]) -> &'static [&'static str] {
    ACTIONS
        .iter()
        .find(|action| action.name == name)
        .and_then(|action| action.commands.iter().find(|path| args.starts_with(path)))
        .unwrap_or_else(|| panic!("{args:?} starts with no command path of {name}"))
}

#[test]
fn under_write_deny_every_write_is_refused_with_the_deciding_line_and_runs_nothing() {
    let lab = Lab::new("deny", "write = \"deny\"");
    let line = format!(
        "nobs: denied by nobs.toml: [actions] write = \"deny\" ({})\n",
        lab.dir.join("nobs.toml").display()
    );
    for (name, args, _) in EXAMPLES {
        let mut lines = vec![args.to_vec()];
        lines.extend(through_action_run(name, args));
        for args in lines {
            let output = lab.nobs(&args);
            assert_eq!(output.status.code(), Some(1), "{args:?}");
            assert_eq!(stderr(&output), line, "{args:?}");
            assert_nothing_ran(&lab, &args);
        }
    }
}

#[test]
fn with_a_nobs_toml_that_cannot_be_read_every_write_is_refused_with_its_error_and_runs_nothing() {
    let lab = Lab::new("broken", "write = \"deny\"\nnobs-t-typo = 1");
    fs::write(lab.dir.join("docker-compose.yml"), "services: {}\n").unwrap();
    let error = nobs_core::locate::locate(&lab.dir, None).unwrap_err();
    let line = format!("nobs: {error}\n");
    assert!(
        line.contains(&lab.dir.join("nobs.toml").display().to_string()),
        "{line}"
    );
    for (name, args, _) in EXAMPLES {
        let mut lines = vec![args.to_vec()];
        lines.extend(through_action_run(name, args));
        if args[0] == "docker" && args[1] != "network" {
            let mut compose = args[..2].to_vec();
            compose.extend(["--compose", "docker-compose.yml"]);
            compose.extend(&args[2..]);
            lines.push(compose);
        }
        for args in lines {
            let output = lab.nobs(&args);
            assert_eq!(output.status.code(), Some(1), "{args:?}");
            assert_eq!(stderr(&output), line, "{args:?}");
            assert_nothing_ran(&lab, &args);
        }
    }
}

#[test]
fn sonda_reads_the_env_file_of_the_environment_the_rule_checked() {
    let here = Lab::new("sonda-here", "write = \"deny\"");
    let there = Lab::new("sonda-there", "write = \"allow\"");
    for lab in [&here, &there] {
        fs::write(
            lab.dir.join(".env"),
            format!(
                "SONDA_SERVER_URL=http://{}\n",
                lab.listener.local_addr().unwrap()
            ),
        )
        .unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .args(["--yes", "--environment"])
        .arg(&there.dir)
        .args(["sonda", "delete", "nobs-t-id"])
        .current_dir(&here.dir)
        .env_remove("NOBS_ENVIRONMENT")
        .env_remove("SONDA_SERVER_URL")
        .env("PATH", here.dir.join("bin"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut answered = false;
    for _ in 0..200 {
        if let Ok((mut stream, _)) = there.listener.accept() {
            stream.set_nonblocking(false).unwrap();
            let _ = stream.read(&mut [0; 4096]);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .unwrap();
            answered = true;
            break;
        }
        if child.try_wait().unwrap().is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    child.wait().unwrap();
    assert!(answered);
    assert!(!here.requested());
}

fn through_action_run<'a>(name: &'a str, args: &[&'a str]) -> Option<Vec<&'a str>> {
    let path = command_path(name, args);
    let first = ACTIONS.iter().find(|action| action.name == name)?.commands[0];
    (path == first).then(|| {
        let mut line = vec!["action", "run", name];
        line.extend(&args[path.len()..]);
        line
    })
}

#[test]
fn under_write_ask_with_no_terminal_and_no_yes_every_write_names_its_target_and_runs_nothing() {
    let lab = Lab::new("ask", "write = \"ask\"");
    let place = lab.place();
    for (name, args, target) in EXAMPLES {
        let output = lab.nobs(args);
        let stderr = stderr(&output);
        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(lines.len(), 2, "{stderr}");
        assert!(
            lines[0].starts_with(&format!("{name} {target} in {place}, ")),
            "{stderr}"
        );
        assert_eq!(
            lines[1],
            "nobs: needs a yes; run it in a terminal, or add --yes"
        );
        assert_nothing_ran(&lab, args);
    }
}

#[test]
fn under_read_deny_a_read_is_refused_with_the_deciding_line() {
    let lab = Lab::new("read-deny", "read = \"deny\"");
    for args in [
        &["status"][..],
        &["logs"],
        &["docker", "logs"],
        &["scenarios"],
        &["sonda", "list"],
    ] {
        let output = lab.nobs(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(
            stderr(&output),
            format!(
                "nobs: denied by nobs.toml: [actions] read = \"deny\" ({})\n",
                lab.dir.join("nobs.toml").display()
            ),
            "{args:?}"
        );
        assert_nothing_ran(&lab, args);
    }
}

#[test]
fn under_write_deny_the_reads_of_network_and_project_render_are_not_refused() {
    let lab = Lab::new("deny-reads", "write = \"deny\"");
    for args in [
        &["docker", "network", "ls"][..],
        &["docker", "network", "inspect", "--name", "nobs-t-net"],
        &["project", "render", "--check"],
    ] {
        let output = lab.nobs(args);
        assert!(
            !stderr(&output).contains("denied"),
            "{args:?}: {}",
            stderr(&output)
        );
    }
    assert_eq!(
        lab.calls(),
        "docker network ls\ndocker network inspect nobs-t-net\n"
    );
}

#[test]
fn without_an_actions_block_and_under_write_allow_a_confirm_write_names_its_target_and_runs_nothing(
) {
    for (key, actions) in [("default", ""), ("allow-confirm", "write = \"allow\"")] {
        let lab = Lab::new(key, actions);
        let place = lab.place();
        for (name, args, target) in EXAMPLES {
            let confirm = ACTIONS
                .iter()
                .any(|action| action.name == *name && action.confirm);
            if !confirm || args[0] == "flap-interface" {
                continue;
            }
            let output = lab.nobs(args);
            let stderr = stderr(&output);
            let lines: Vec<&str> = stderr.lines().collect();
            assert_eq!(output.status.code(), Some(1), "{args:?}");
            assert_eq!(lines.len(), 2, "{stderr}");
            assert!(
                lines[0].starts_with(&format!("{name} {target} in {place}, ")),
                "{stderr}"
            );
            assert_eq!(
                lines[1],
                "nobs: needs a yes; run it in a terminal, or add --yes"
            );
            assert_nothing_ran(&lab, args);
        }
    }
}

#[test]
fn without_an_actions_block_up_runs_without_a_question() {
    let lab = Lab::new("default-up", "");
    fs::write(lab.dir.join("docker-compose.yml"), "services: {}\n").unwrap();
    let output = lab.nobs(&["up"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(
        !stderr(&output).contains("needs a yes"),
        "{}",
        stderr(&output)
    );
    assert!(lab.calls().starts_with("docker compose"), "{}", lab.calls());
}

#[test]
fn under_write_allow_a_write_runs_without_a_question() {
    let lab = Lab::new("allow", "write = \"allow\"");
    let output = lab.nobs(&["docker", "network", "ls"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    assert_eq!(lab.calls(), "docker network ls\n");
}
