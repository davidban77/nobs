use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

#[path = "../../tests/support/stub.rs"]
mod stub;

#[path = "support/common.rs"]
mod common;

use common::{compose_fixture, fixture_path, path_with, topology_fixture};
use stub::Stub;

const ADDRESSES: &str = "\
grafana                http://localhost:3000
metrics (Prometheus)   http://localhost:9090
logs (Loki)            http://localhost:3001
alerts (Alertmanager)  http://localhost:9093
sot (Infrahub)         http://localhost:8000
flows (Prefect)        http://localhost:4200
sonda                  http://localhost:8085
";

#[test]
fn a_missing_compose_file_exits_1_and_names_the_file() {
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["docker", "ps", "--compose", "missing.yml"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("compose file not found"), "{stderr}");
    assert!(stderr.contains("missing.yml"), "{stderr}");
}

#[test]
fn nobs_exits_1_and_says_so_when_docker_cannot_start() {
    let empty = empty_folder();
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["docker", "ps", "--compose"])
        .arg(compose_fixture())
        .env("PATH", &empty)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot run docker"), "{stderr}");
}

#[test]
fn docker_ps_from_a_bare_folder_exits_1_and_says_no_lab_was_found() {
    let output = nobs_from_a_bare_folder(&["docker", "ps"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no environment found from here"),
        "{stderr}"
    );
    assert!(!stderr.contains("cannot run"), "{stderr}");
}

#[test]
fn a_scenario_from_a_bare_folder_exits_1_and_says_no_lab_was_found() {
    let output = nobs_from_a_bare_folder(&["docker", "ps", "--scenario", "ch5"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no environment found from here"),
        "{stderr}"
    );
    assert!(!stderr.contains("cannot run"), "{stderr}");
}

#[test]
fn every_command_exits_with_the_code_of_the_docker_program_on_path() {
    let dir = fake_docker("passthrough");
    let path = path_with(&dir);
    let fixture = compose_fixture();
    let file = fixture.to_str().unwrap();
    let commands: [Vec<&str>; 13] = [
        vec!["build", "--compose", file],
        vec!["pull", "--compose", file],
        vec!["exec", "--compose", file, "sleeper", "true"],
        vec!["debug", "--compose", file],
        vec!["start", "--compose", file],
        vec!["stop", "--compose", file],
        vec!["restart", "--compose", file],
        vec!["logs", "--compose", file],
        vec!["ps", "--compose", file],
        vec!["destroy", "--compose", file],
        vec!["rm", "--compose", file],
        vec!["update", "--compose", file],
        vec!["network", "ls"],
    ];

    for command in commands {
        let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
            .arg("--yes")
            .arg("docker")
            .args(&command)
            .env("PATH", &path)
            .env("NOBS_T_CODE", "5")
            .output()
            .unwrap();

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(5), "{command:?}: {stderr}");
    }
}

#[test]
fn a_value_from_dot_env_reaches_the_docker_child() {
    let dir = fake_docker("dot-env");
    std::fs::write(dir.join(".env"), "NOBS_T_CODE=5\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["docker", "ps", "--compose"])
        .arg(compose_fixture())
        .current_dir(&dir)
        .env("PATH", path_with(&dir))
        .env_remove("NOBS_T_CODE")
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(5), "{stderr}");
}

#[test]
fn an_empty_key_in_dot_env_exits_1_before_docker_starts() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-empty-key");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(".env"), "=x\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["docker", "ps", "--compose"])
        .arg(compose_fixture())
        .current_dir(&dir)
        .env("PATH", empty_folder())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("empty key"), "{stderr}");
    assert!(!stderr.contains("cannot run docker"), "{stderr}");
}

#[test]
fn a_missing_topology_exits_1_and_names_the_file() {
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["containerlab", "deploy", "missing.clab.yml"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("topology file not found"), "{stderr}");
    assert!(stderr.contains("missing.clab.yml"), "{stderr}");
}

#[test]
fn nobs_exits_1_and_says_so_when_sudo_cannot_start() {
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["containerlab", "deploy"])
        .arg(topology_fixture())
        .env("PATH", empty_folder())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot run sudo"), "{stderr}");
}

#[test]
fn containerlab_deploy_from_a_bare_folder_exits_1_and_says_no_lab_was_found() {
    let output = nobs_from_a_bare_folder(&["containerlab", "deploy"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no environment found from here"),
        "{stderr}"
    );
    assert!(!stderr.contains("cannot run"), "{stderr}");
}

#[test]
fn every_containerlab_command_gives_sudo_the_variable_names_and_exits_with_its_code() {
    let dir = fake_sudo("fake-sudo");
    let seen = dir.join("seen");
    let topology = topology_fixture();
    let cases = [("deploy", ""), ("destroy", " --cleanup"), ("inspect", "")];

    for (command, tail) in cases {
        let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
            .arg("--yes")
            .args(["containerlab", command])
            .arg(&topology)
            .env("PATH", path_with(&dir))
            .env("NOBS_T_LABEL", "nobs-t-test")
            .output()
            .unwrap();

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(5), "{command}: {stderr}");
        assert_eq!(
            std::fs::read_to_string(&seen).unwrap(),
            format!(
                "--preserve-env=NOBS_T_LABEL containerlab {command} -t {}{tail}\nnobs-t-test\n",
                topology.display()
            ),
            "{command}"
        );
    }
}

#[test]
fn a_value_from_dot_env_reaches_the_containerlab_child() {
    let dir = fake_sudo("fake-sudo-dot-env");
    std::fs::write(dir.join(".env"), "NOBS_T_LABEL=nobs-t-from-dot-env\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["containerlab", "deploy"])
        .arg(topology_fixture())
        .current_dir(&dir)
        .env("PATH", path_with(&dir))
        .env_remove("NOBS_T_LABEL")
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(5), "{stderr}");
    let seen = std::fs::read_to_string(dir.join("seen")).unwrap();
    assert_eq!(seen.lines().nth(1), Some("nobs-t-from-dot-env"), "{seen}");
}

#[test]
fn the_address_in_dot_env_is_used_when_nothing_else_is_given() {
    let (a, b) = (health_stub(), health_stub());
    let dir = sonda_folder(
        "sonda-dot-env-address",
        Some(&format!("SONDA_SERVER_URL={}\n", a.url())),
    );

    let output = nobs_sonda(&dir, &["health"], &[]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!((a.requests().len(), b.requests().len()), (1, 0));
}

#[test]
fn the_address_in_the_shell_beats_dot_env() {
    let (a, b) = (health_stub(), health_stub());
    let dir = sonda_folder(
        "sonda-shell-address",
        Some(&format!("SONDA_SERVER_URL={}\n", a.url())),
    );

    let output = nobs_sonda(&dir, &["health"], &[("SONDA_SERVER_URL", b.url())]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!((a.requests().len(), b.requests().len()), (0, 1));
}

#[test]
fn the_server_flag_beats_the_shell_address() {
    let (a, b) = (health_stub(), health_stub());
    let dir = sonda_folder("sonda-flag-address", None);

    let output = nobs_sonda(
        &dir,
        &["--server", a.url(), "health"],
        &[("SONDA_SERVER_URL", b.url())],
    );

    assert_eq!(output.status.code(), Some(0));
    assert_eq!((a.requests().len(), b.requests().len()), (1, 0));
}

#[test]
fn an_empty_server_flag_counts_as_not_given() {
    let (a, b) = (health_stub(), health_stub());
    let dir = sonda_folder("sonda-empty-address", None);

    let output = nobs_sonda(
        &dir,
        &["--server", "", "health"],
        &[("SONDA_SERVER_URL", b.url())],
    );

    assert_eq!(output.status.code(), Some(0));
    assert_eq!((a.requests().len(), b.requests().len()), (0, 1));
}

#[test]
fn the_key_in_dot_env_is_sent_as_a_bearer_token() {
    let a = list_stub();
    let dir = sonda_folder("sonda-dot-env-key", Some("SONDA_API_KEY=k\n"));

    let output = nobs_sonda(&dir, &["--server", a.url(), "list"], &[]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(a.requests()[0].header("Authorization"), Some("Bearer k"));
}

#[test]
fn the_api_key_flag_beats_the_shell_key() {
    let a = list_stub();
    let dir = sonda_folder("sonda-flag-key", None);

    let output = nobs_sonda(
        &dir,
        &["--server", a.url(), "--api-key", "f", "list"],
        &[("SONDA_API_KEY", "s")],
    );

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(a.requests()[0].header("Authorization"), Some("Bearer f"));
}

#[test]
fn an_empty_key_in_dot_env_sends_no_authorization_header() {
    let a = list_stub();
    let dir = sonda_folder("sonda-empty-key", Some("SONDA_API_KEY=\n"));

    let output = nobs_sonda(&dir, &["--server", a.url(), "list"], &[]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(a.requests()[0].header("Authorization"), None);
}

#[test]
fn an_empty_shell_address_lets_dot_env_give_the_address() {
    let a = health_stub();
    let dir = sonda_folder(
        "sonda-empty-shell-address",
        Some(&format!("SONDA_SERVER_URL={}\n", a.url())),
    );

    let output = nobs_sonda(&dir, &["health"], &[("SONDA_SERVER_URL", "")]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(a.requests().len(), 1);
}

#[test]
fn an_empty_shell_key_lets_dot_env_give_the_key() {
    let a = list_stub();
    let dir = sonda_folder("sonda-empty-shell-key", Some("SONDA_API_KEY=k\n"));

    let output = nobs_sonda(
        &dir,
        &["--server", a.url(), "list"],
        &[("SONDA_API_KEY", "")],
    );

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(a.requests()[0].header("Authorization"), Some("Bearer k"));
}

#[test]
fn the_dot_env_of_the_environment_folder_reaches_docker_from_below_it() {
    let copy = environment_copy("environment-below");
    let bin = probe_docker("probe-docker-below");

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .arg("ps")
        .current_dir(copy.join("sub"))
        .env("PATH", path_with(&bin))
        .env_remove("NOBS_T_PROBE")
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let folder = std::fs::canonicalize(&copy).unwrap();
    assert_eq!(
        std::fs::read_to_string(bin.join("seen")).unwrap(),
        format!(
            "compose --project-name nobs-t-one -f {}/docker-compose.yml ps --all\nfrom-env\n",
            folder.display()
        )
    );
}

#[test]
fn nobs_environment_names_the_environment_folder_from_a_bare_folder() {
    let copy = environment_copy("environment-nobs-environment");
    let bin = probe_docker("probe-docker-nobs-environment");

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .arg("ps")
        .current_dir(empty_folder())
        .env("PATH", path_with(&bin))
        .env("NOBS_ENVIRONMENT", &copy)
        .env_remove("NOBS_T_PROBE")
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert_eq!(
        std::fs::read_to_string(bin.join("seen")).unwrap(),
        format!(
            "compose --project-name nobs-t-one -f {}/docker-compose.yml ps --all\nfrom-env\n",
            copy.display()
        )
    );
}

#[test]
fn the_dot_env_of_the_lab_folder_reaches_docker_compose_from_below_it() {
    let copy = environment_copy("environment-docker-below");
    let bin = probe_docker("probe-docker-compose-below");

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["docker", "ps"])
        .current_dir(copy.join("sub"))
        .env("PATH", path_with(&bin))
        .env_remove("NOBS_T_PROBE")
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let folder = std::fs::canonicalize(&copy).unwrap();
    assert_eq!(
        std::fs::read_to_string(bin.join("seen")).unwrap(),
        format!(
            "compose --project-name nobs-t-one -f {}/docker-compose.yml ps --all\nfrom-env\n",
            folder.display()
        )
    );
}

#[test]
fn the_dot_env_of_an_environment_named_below_the_current_folder_reaches_docker() {
    let copy = environment_copy("environment-scan/nobs-t-one");
    let bin = probe_docker("probe-docker-scan");
    let named = std::fs::canonicalize(&copy).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["-e", named.to_str().unwrap(), "ps"])
        .current_dir(copy.parent().unwrap())
        .env("PATH", path_with(&bin))
        .env_remove("NOBS_T_PROBE")
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let folder = std::fs::canonicalize(&copy).unwrap();
    assert_eq!(
        std::fs::read_to_string(bin.join("seen")).unwrap(),
        format!(
            "compose --project-name nobs-t-one -f {}/docker-compose.yml ps --all\nfrom-env\n",
            folder.display()
        )
    );
}

fn environment_show_in(dir: &Path) -> String {
    environment_show_with(dir, stub::CLOSED_URL)
}

fn environment_show_with(dir: &Path, metrics: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["environment", "show"])
        .current_dir(dir)
        .env_remove("NOBS_ENVIRONMENT")
        .env("METRICS_URL", metrics)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn environment_show_prints_every_block_of_env_one() {
    let folder = std::fs::canonicalize(fixture_path("env-one")).unwrap();
    assert_eq!(
        environment_show_in(&folder.join("sub")),
        format!(
            "\
name           nobs-t-one
title          Environment one
folder         {}
file           nobs.toml
sot            infrahub; schema infrahub/schema.yml
devices        simulated (read and checked; shown only, it does not change how nobs reaches devices); network env-nobs-t-one
observability  metrics prometheus, logs loki, alerts alertmanager (read and checked; addresses come from METRICS_URL, LOGS_URL and ALERTS_URL)
found          metrics not reached
services       compose; file docker-compose.yml; project nobs-t-one
actions        read allow, write allow (read and checked; every action follows it)
extras         [workshop] block: nobs workshop rca, evidence, cycle, page, try-it, reset, preflight
",
            folder.display()
        )
    );
}

#[test]
fn environment_show_lists_the_kinds_of_data_the_metrics_have() {
    let folder = std::fs::canonicalize(fixture_path("env-one")).unwrap();
    let series = |metric: &str| {
        format!(r#"{{"metric":{{"__name__":"{metric}","device":"srl1"}},"value":[1,"1"]}}"#)
    };
    let answer = |result: &str| {
        format!(r#"{{"status":"success","data":{{"resultType":"vector","result":[{result}]}}}}"#)
    };
    let both = answer(&[series("interface_oper_state"), series("bgp_oper_state")].join(","));
    let interfaces = answer(&series("interface_admin_state"));
    let shown = |body: &str| {
        let stub = Stub::start(&[("GET", "/api/v1/query*", 200, body)]);
        environment_show_with(&folder, stub.url())
    };

    assert!(shown(&both).contains("\nfound          interfaces, BGP sessions\n"));
    assert!(shown(&interfaces).contains("\nfound          interfaces\n"));
    assert!(shown(&answer("")).contains("\nfound          nothing yet\n"));
    assert!(environment_show_in(&folder).contains("\nfound          metrics not reached\n"));
}

#[test]
fn environment_show_waits_at_most_two_seconds_for_the_metrics() {
    let folder = std::fs::canonicalize(fixture_path("env-one")).unwrap();
    let stub = Stub::start_silent(Duration::from_secs(20));
    let started = Instant::now();

    let shown = environment_show_with(&folder, stub.url());

    assert!(
        shown.contains("\nfound          metrics not reached\n"),
        "{shown}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn environment_show_in_the_book_lab_names_its_lab_vars_file() {
    let folder = std::fs::canonicalize(fixture_path("book-lab")).unwrap();
    assert_eq!(
        environment_show_in(&folder),
        format!(
            "\
name           book-lab
title          book-lab
folder         {}
file           none; found as a book lab
sot            file; path containerlab/lab_vars.yml
devices        ssh (default; shown only, it does not change how nobs reaches devices); topology containerlab/lab.yml; network network-observability
observability  metrics prometheus, logs loki, alerts alertmanager (default; addresses come from METRICS_URL, LOGS_URL and ALERTS_URL)
found          metrics not reached
services       compose; file docker-compose.yml
actions        read allow, write allow (default; every action follows it)
extras         none
",
            folder.display()
        )
    );
}

#[test]
fn environment_show_in_a_project_names_its_project_file() {
    let folder = std::fs::canonicalize(fixture_path("project-two-node")).unwrap();
    assert_eq!(
        environment_show_in(&folder),
        format!(
            "\
name           project-two-node
title          project-two-node
folder         {}
file           none; found as a project
sot            file; path nobs_project.yml
devices        ssh (default; shown only, it does not change how nobs reaches devices)
observability  metrics prometheus, logs loki, alerts alertmanager (default; addresses come from METRICS_URL, LOGS_URL and ALERTS_URL)
found          metrics not reached
services       compose; file docker-compose.yml
actions        read allow, write allow (default; every action follows it)
extras         none
",
            folder.display()
        )
    );
}

#[test]
fn environment_show_in_a_topology_folder_names_its_topology_file() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("show-topology");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("containerlab")).unwrap();
    std::fs::copy(
        fixture_path("srlinux-two-node").join("lab.clab.yml"),
        dir.join("containerlab/lab.clab.yml"),
    )
    .unwrap();
    let folder = std::fs::canonicalize(&dir).unwrap();
    assert_eq!(
        environment_show_in(&folder),
        format!(
            "\
name           show-topology
title          show-topology
folder         {}
file           none; found as a topology
sot            file; path containerlab/lab.clab.yml
devices        ssh (default; shown only, it does not change how nobs reaches devices); topology containerlab/lab.clab.yml
observability  metrics prometheus, logs loki, alerts alertmanager (default; addresses come from METRICS_URL, LOGS_URL and ALERTS_URL)
found          metrics not reached
services       compose; file docker-compose.yml
actions        read allow, write allow (default; every action follows it)
extras         none
",
            folder.display()
        )
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn environment_show_in_a_compose_lab_without_a_data_file_says_how_to_add_one() {
    let folder = std::fs::canonicalize(fixture_path("one-service")).unwrap();
    let shown = environment_show_in(&folder);
    assert!(
        shown.contains("\nfile           none; found as a compose environment\n"),
        "{shown}"
    );
    assert!(
        shown.contains(
            "\nsot            none: add containerlab/lab_vars.yml or a nobs.toml with a [sot] block\n"
        ),
        "{shown}"
    );
}

#[test]
fn environment_show_with_external_services_denies_writes_and_shows_versions() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("show-external");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("nobs.toml"),
        "[sot]\nbackend = \"infrahub\"\nversion = \"1.11\"\n[observability]\nmetrics = { backend = \"prometheus\", version = \"3\" }\n[services]\nhost = \"external\"\n",
    )
    .unwrap();
    let shown = environment_show_in(&dir);
    assert!(shown.contains("\nfile           nobs.toml\n"), "{shown}");
    assert!(
        shown.contains("\nsot            infrahub 1.11 (shown only)\n"),
        "{shown}"
    );
    assert!(
        shown.contains("\nobservability  metrics prometheus 3 (shown only), logs loki, alerts alertmanager (read and checked; addresses come from METRICS_URL, LOGS_URL and ALERTS_URL)\n"),
        "{shown}"
    );
    assert!(shown.contains("\nservices       external\n"), "{shown}");
    assert!(
        shown.contains(
            "\nactions        read allow, write deny (read and checked; every action follows it)\n"
        ),
        "{shown}"
    );
    assert!(shown.ends_with("\nextras         none\n"), "{shown}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn environment_list_lists_the_environment_below_the_current_folder() {
    let repo = fixture_path("environments-repo");

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["environment", "list"])
        .current_dir(&repo)
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let folder = std::fs::canonicalize(repo.join("environments/nobs-t-two")).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("nobs-t-two  Environment two  {}\n", folder.display())
    );
}

#[test]
fn the_help_page_in_an_environment_lists_ps() {
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .arg("--help")
        .current_dir(fixture_path("env-one"))
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    assert!(
        stdout
            .lines()
            .any(|line| line.trim_start().starts_with("ps ")),
        "{stdout}"
    );
}

#[test]
fn a_bare_up_from_below_an_environment_runs_compose_up_and_prints_the_seven_addresses() {
    let copy = environment_copy("environment-up");
    let bin = probe_docker("probe-docker-up");

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .arg("up")
        .current_dir(copy.join("sub"))
        .env("PATH", path_with(&bin))
        .env_remove("NOBS_T_PROBE")
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    let folder = std::fs::canonicalize(&copy).unwrap();
    assert_eq!(
        std::fs::read_to_string(bin.join("seen")).unwrap(),
        format!(
            "compose --project-name nobs-t-one -f {}/docker-compose.yml up -d\nfrom-env\n",
            folder.display()
        )
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), ADDRESSES);
}

#[test]
fn restart_with_no_service_prints_the_seven_labelled_addresses() {
    let copy = environment_copy("environment-restart");
    let bin = probe_docker("probe-docker-restart");

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .arg("restart")
        .current_dir(&copy)
        .env("PATH", path_with(&bin))
        .env_remove("NOBS_T_PROBE")
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("building the images; nobs --verbose shows the build log\nbuild done; 0 lines of build log folded\n{ADDRESSES}")
    );
}

#[test]
fn a_failing_docker_makes_up_exit_with_its_code_and_print_no_address() {
    let copy = environment_copy("environment-up-fails");
    let bin = fake_docker("fake-docker-up-fails");

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .arg("up")
        .current_dir(&copy)
        .env("PATH", path_with(&bin))
        .env("NOBS_T_CODE", "3")
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(3), "{}", stderr_of(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("http://"), "{stdout}");
}

#[test]
fn a_foreign_stack_stops_up_with_a_message_naming_it_and_its_containers() {
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("environment-guard");
    let _ = std::fs::remove_dir_all(&scratch);
    let two = scratch.join("environments/nobs-t-two");
    let one = scratch.join("environments/nobs-t-one");
    std::fs::create_dir_all(&two).unwrap();
    std::fs::create_dir_all(&one).unwrap();
    std::fs::copy(
        fixture_path("environments-repo/environments/nobs-t-two/nobs.toml"),
        two.join("nobs.toml"),
    )
    .unwrap();
    for file in ["nobs.toml", "docker-compose.yml"] {
        std::fs::copy(fixture_path("env-one").join(file), one.join(file)).unwrap();
    }
    let bin = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("guard-docker");
    std::fs::create_dir_all(&bin).unwrap();
    let _ = std::fs::remove_file(bin.join("seen"));
    let script = bin.join("docker");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nif [ \"$1\" = ps ]; then echo sonda-server; exit 0; fi\necho \"$*\" >> '{seen}'\n",
            seen = bin.join("seen").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let named = std::fs::canonicalize(&one).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["-e", named.to_str().unwrap(), "up"])
        .current_dir(&scratch)
        .env("PATH", path_with(&bin))
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr_of(&output),
        format!(
            "nobs: containers of the Environment two environment are present and share names and ports with this one: sonda-server; run nobs -e {} down first\n",
            std::fs::canonicalize(&two).unwrap().display()
        )
    );
    assert!(output.stdout.is_empty());
    assert!(!bin.join("seen").exists());

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["-e", "environments/nobs-t-one", "up"])
        .current_dir(&scratch)
        .env("PATH", path_with(&bin))
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr_of(&output),
        format!(
            "nobs: containers of the Environment two environment are present and share names and ports with this one: sonda-server; run nobs -e {} down first\n",
            std::fs::canonicalize(&two).unwrap().display()
        )
    );
    assert!(output.stdout.is_empty());
    assert!(!bin.join("seen").exists());
    std::fs::remove_dir_all(&scratch).unwrap();
}

#[test]
fn a_guard_question_that_fails_still_lets_up_go_on_and_shows_the_docker_error() {
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("environment-guard-fails");
    let _ = std::fs::remove_dir_all(&scratch);
    let two = scratch.join("environments/nobs-t-two");
    let one = scratch.join("environments/nobs-t-one");
    std::fs::create_dir_all(&two).unwrap();
    std::fs::create_dir_all(&one).unwrap();
    std::fs::copy(
        fixture_path("environments-repo/environments/nobs-t-two/nobs.toml"),
        two.join("nobs.toml"),
    )
    .unwrap();
    for file in ["nobs.toml", "docker-compose.yml"] {
        std::fs::copy(fixture_path("env-one").join(file), one.join(file)).unwrap();
    }
    let bin = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("guard-docker-fails");
    std::fs::create_dir_all(&bin).unwrap();
    let _ = std::fs::remove_file(bin.join("seen"));
    let script = bin.join("docker");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nif [ \"$1\" = ps ]; then echo sonda-server; echo nobs-t-guard-stderr >&2; exit 3; fi\necho \"$*\" >> '{seen}'\n",
            seen = bin.join("seen").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let named = std::fs::canonicalize(&one).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(["-e", named.to_str().unwrap(), "up"])
        .current_dir(&scratch)
        .env("PATH", path_with(&bin))
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(
        std::fs::read_to_string(bin.join("seen")).unwrap(),
        format!(
            "compose --project-name nobs-t-one -f {}/docker-compose.yml up -d\n",
            std::fs::canonicalize(&one).unwrap().display()
        )
    );
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains("nobs-t-guard-stderr"),
        "stderr of nobs was {stderr:?}"
    );
    std::fs::remove_dir_all(&scratch).unwrap();
}

#[test]
fn a_bare_up_from_a_bare_folder_says_it_needs_an_environment_with_a_nobs_toml() {
    let output = nobs_from_a_bare_folder(&["up"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr_of(&output),
        "nobs: up needs an environment with a nobs.toml\n"
    );
}

#[test]
fn every_plain_command_in_a_folder_without_a_nobs_toml_says_it_needs_one() {
    let lab = fixture_path("labcli-example");
    for words in [
        &["up"][..],
        &["status"],
        &["sot", "load"],
        &["workshop", "reset"],
    ] {
        let output = nobs_in(&lab, words);

        assert_eq!(output.status.code(), Some(1), "{words:?}");
        assert_eq!(
            stderr_of(&output),
            format!(
                "nobs: {} needs an environment with a nobs.toml\n",
                words.join(" ")
            ),
            "{words:?}"
        );
    }
}

#[test]
fn the_eight_stack_commands_in_a_book_lab_point_to_nobs_lab_deploy() {
    let book = fixture_path("book-lab");
    for word in [
        "up", "down", "destroy", "restart", "ps", "logs", "exec", "build",
    ] {
        let mut words = vec![word];
        if word == "exec" {
            words.push("grafana");
        }

        let output = nobs_in(&book.join("chapters"), &words);

        assert_eq!(output.status.code(), Some(1), "{word}");
        assert_eq!(
            stderr_of(&output),
            format!("nobs: {word} does not work in a book lab; use nobs lab deploy and the other nobs lab commands\n"),
            "{word}"
        );
        assert!(output.stdout.is_empty(), "{word}");
    }

    let output = nobs_in(&book, &["status"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr_of(&output),
        "nobs: status needs an environment with a nobs.toml\n"
    );
}

#[test]
fn a_book_lab_with_a_nobs_toml_runs_the_commands_that_need_one() {
    let book = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("book-lab-with-nobs-toml");
    let _ = std::fs::remove_dir_all(&book);
    std::fs::create_dir_all(book.join("chapters")).unwrap();
    std::fs::create_dir_all(book.join("containerlab")).unwrap();
    std::fs::write(book.join("containerlab/lab.yml"), "name: book\n").unwrap();
    std::fs::write(
        book.join("nobs.toml"),
        "[sot]\nbackend = \"file\"\npath = \"containerlab/lab_vars.yml\"\n",
    )
    .unwrap();

    let output = nobs_in(&book, &["workshop", "rca"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr_of(&output),
        "nobs: workshop rca needs a [workshop] block in nobs.toml\n"
    );

    let output = nobs_in(&book, &["up"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr_of(&output),
        "nobs: up does not work in a book lab; use nobs lab deploy and the other nobs lab commands\n"
    );
    std::fs::remove_dir_all(&book).unwrap();
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn nobs_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(args)
        .current_dir(dir)
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap()
}

fn nobs_from_a_bare_folder(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .args(args)
        .current_dir(empty_folder())
        .env("PATH", empty_folder())
        .env_remove("NOBS_ENVIRONMENT")
        .output()
        .unwrap()
}

fn environment_copy(name: &str) -> PathBuf {
    let copy = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&copy);
    std::fs::create_dir_all(copy.join("sub")).unwrap();
    for file in ["nobs.toml", "docker-compose.yml"] {
        std::fs::copy(fixture_path("env-one").join(file), copy.join(file)).unwrap();
    }
    std::fs::write(copy.join(".env"), "NOBS_T_PROBE=from-env\n").unwrap();
    copy
}

fn probe_docker(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let _ = std::fs::remove_file(dir.join("seen"));
    let script = dir.join("docker");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$*\" > '{seen}'\necho \"$NOBS_T_PROBE\" >> '{seen}'\n",
            seen = dir.join("seen").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

fn health_stub() -> Stub {
    Stub::start(&[("GET", "/health", 200, r#"{"status":"ok"}"#)])
}

fn list_stub() -> Stub {
    Stub::start(&[("GET", "/scenarios", 200, r#"{"scenarios":[]}"#)])
}

fn sonda_folder(name: &str, dot_env: Option<&str>) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    match dot_env {
        Some(text) => std::fs::write(dir.join(".env"), text).unwrap(),
        None => {
            let _ = std::fs::remove_file(dir.join(".env"));
        }
    }
    dir
}

fn nobs_sonda(dir: &Path, args: &[&str], shell: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nobs"))
        .arg("--yes")
        .arg("sonda")
        .args(args)
        .current_dir(dir)
        .env_remove("SONDA_SERVER_URL")
        .env_remove("SONDA_API_KEY")
        .envs(shell.iter().copied())
        .output()
        .unwrap()
}

fn fake_sudo(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("sudo");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$*\" > '{seen}'\necho \"$NOBS_T_LABEL\" >> '{seen}'\nexit 5\n",
            seen = dir.join("seen").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

fn empty_folder() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("empty-path");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake_docker(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("docker");
    std::fs::write(&script, "#!/bin/sh\nexit \"${NOBS_T_CODE:-9}\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}
