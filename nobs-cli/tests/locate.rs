#[path = "support/common.rs"]
mod common;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use clap::Parser;
use common::{closed_port_url, enter, fixture_path, stderr};
use nobs_cli::{run, Cli};
use nobs_core::runner::FakeRunner;

struct Bare(PathBuf);

impl Bare {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nobs-cli-bare-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Bare {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn nobs(args: &[&str]) -> (i32, FakeRunner) {
    let runner = FakeRunner::returning(0);
    let mut line = vec!["nobs", "--yes"];
    line.extend(args);
    let code = run(Cli::try_parse_from(line).unwrap(), &runner);
    (code, runner)
}

fn binary(args: &[&str]) -> Output {
    binary_with(args, &[])
}

fn binary_with(args: &[&str], vars: &[(&str, &Path)]) -> Output {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_nobs"));
    command
        .args(args)
        .env_remove("NOBS_ENVIRONMENT")
        .env("PATH", "");
    for (name, value) in vars {
        command.env(name, value);
    }
    command.output().unwrap()
}

fn compose_ps(project: Option<&str>, file: &Path, services: &[&str]) -> Vec<OsString> {
    let mut list = vec![OsString::from("compose")];
    if let Some(name) = project {
        list.extend(["--project-name".into(), name.into()]);
    }
    list.extend(["-f".into(), file.as_os_str().to_owned()]);
    list.extend(["ps", "--all"].iter().chain(services).map(OsString::from));
    list
}

fn inspect(file: &Path) -> Vec<OsString> {
    vec!["inspect".into(), "-t".into(), file.as_os_str().to_owned()]
}

#[test]
fn ps_from_below_an_environment_folder_runs_with_its_project() {
    let here = enter(&fixture_path("env-one/sub"));
    let file = here.parent().unwrap().join("docker-compose.yml");

    let (code, runner) = nobs(&["ps"]);

    assert_eq!(code, 0);
    let calls = runner.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "docker");
    assert_eq!(calls[0].args, compose_ps(Some("nobs-t-one"), &file, &[]));

    let (code, runner) = nobs(&["ps", "sleeper"]);

    assert_eq!(code, 0);
    assert_eq!(
        runner.calls()[0].args,
        compose_ps(Some("nobs-t-one"), &file, &["sleeper"])
    );
}

#[test]
fn an_environment_named_below_the_current_folder_has_its_missing_compose_file_named() {
    let here = enter(&fixture_path("environments-repo"));
    let two = here.join("environments/nobs-t-two");
    let file = two.join("docker-compose.yml");
    let named = ["-e", two.to_str().unwrap(), "ps"];

    let (code, runner) = nobs(&named);

    assert_eq!(code, 1);
    assert!(runner.calls().is_empty());
    let output = binary(&named);
    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr(&output);
    assert!(
        stderr.contains(&format!("compose file not found: {}", file.display())),
        "{stderr}"
    );
}

#[test]
fn a_workshop_name_as_the_first_word_is_a_usage_error_with_exit_2() {
    enter(&fixture_path("environments-repo"));

    for name in ["nobs-t-none", "nobs-t-two"] {
        assert!(Cli::try_parse_from(["nobs", name, "ps"]).is_err(), "{name}");
        let output = binary(&[name, "ps"]);
        assert_eq!(output.status.code(), Some(2), "{name}");
        let stderr = stderr(&output);
        assert!(
            stderr.contains(&format!("unrecognized subcommand '{name}'")),
            "{stderr}"
        );
        assert!(output.stdout.is_empty(), "{name}");
    }
}

#[test]
fn a_bad_nobs_toml_met_by_the_walk_stops_an_environment_command_with_exit_1() {
    let bare = Bare::new("bad-toml");
    fs::write(
        bare.0.join("nobs.toml"),
        "colour = \"red\"\n[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n",
    )
    .unwrap();
    enter(&bare.0);

    let (code, runner) = nobs(&["ps"]);

    assert_eq!(code, 1);
    assert!(runner.calls().is_empty());
    let output = binary(&["ps"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("nobs.toml: colour: unknown key"),
        "{stderr}"
    );
}

#[test]
fn an_old_nobs_toml_with_kind_is_refused_with_exit_1() {
    let bare = Bare::new("old-toml");
    fs::write(
        bare.0.join("nobs.toml"),
        "kind = \"workshop\"\nname = \"x\"\n",
    )
    .unwrap();
    let here = enter(&bare.0);

    for args in [
        &["ps"][..],
        &["environment", "list"][..],
        &["docker", "ps"][..],
    ] {
        let output = binary(args);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert_eq!(
            stderr,
            format!(
                "nobs: {}: kind: no longer used; nobs.toml now describes an environment\n",
                here.join("nobs.toml").display()
            ),
            "{args:?}"
        );
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}

#[test]
fn a_scenario_in_a_book_lab_uses_the_chapter_compose_file() {
    let here = enter(&fixture_path("book-lab/chapters/ch1"));

    let (code, runner) = nobs(&["docker", "ps", "-s", "ch1"]);

    assert_eq!(code, 0);
    assert_eq!(
        runner.calls()[0].args,
        compose_ps(Some("netobs"), &here.join("docker-compose.yml"), &[])
    );
}

#[test]
fn a_nobs_toml_project_beside_the_book_layout_reaches_docker() {
    let copy = Bare::new("book-project");
    for file in ["chapters/ch1/docker-compose.yml", "containerlab/lab.yml"] {
        let target = copy.0.join(file);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(fixture_path("book-lab").join(file), target).unwrap();
    }
    fs::write(
        copy.0.join("nobs.toml"),
        "[sot]\nbackend = \"file\"\npath = \"containerlab/lab.yml\"\n[services]\nproject = \"p\"\n",
    )
    .unwrap();
    let here = enter(&copy.0);

    let (code, runner) = nobs(&["docker", "ps", "-s", "ch1"]);

    assert_eq!(code, 0);
    assert_eq!(
        runner.calls()[0].args,
        compose_ps(
            Some("p"),
            &here.join("chapters/ch1/docker-compose.yml"),
            &[]
        )
    );
}

#[test]
fn containerlab_in_a_book_lab_uses_lab_yml() {
    let here = enter(&fixture_path("book-lab/chapters/ch1"));
    let book = here.parent().unwrap().parent().unwrap();

    let (code, runner) = nobs(&["containerlab", "inspect", "--no-sudo"]);

    assert_eq!(code, 0);
    let calls = runner.calls();
    assert_eq!(calls[0].program, "containerlab");
    assert_eq!(calls[0].args, inspect(&book.join("containerlab/lab.yml")));
}

#[test]
fn containerlab_in_a_labcli_lab_falls_back_to_lab_clab_yml() {
    let here = enter(&fixture_path("labcli-example"));

    let (code, runner) = nobs(&["containerlab", "inspect", "--no-sudo"]);

    assert_eq!(code, 0);
    assert_eq!(
        runner.calls()[0].args,
        inspect(&here.join("containerlab/lab.clab.yml"))
    );
}

#[test]
fn containerlab_in_a_labcli_lab_prefers_lab_clab_yaml() {
    let here = enter(&fixture_path("labcli-yaml"));

    let (code, runner) = nobs(&["containerlab", "inspect", "--no-sudo"]);

    assert_eq!(code, 0);
    assert_eq!(
        runner.calls()[0].args,
        inspect(&here.join("containerlab/lab.clab.yaml"))
    );
}

#[test]
fn docker_in_a_lab_with_a_project_override_passes_the_project_name() {
    let here = enter(&fixture_path("labcli-yaml"));

    let (code, runner) = nobs(&["docker", "ps"]);

    assert_eq!(code, 0);
    assert_eq!(
        runner.calls()[0].args,
        compose_ps(Some("nobs-t-yaml"), &here.join("docker-compose.yml"), &[])
    );
}

#[test]
fn docker_in_an_environment_folder_passes_the_environment_project_name() {
    let here = enter(&fixture_path("env-one"));

    let (code, runner) = nobs(&["docker", "ps"]);

    assert_eq!(code, 0);
    assert_eq!(
        runner.calls()[0].args,
        compose_ps(Some("nobs-t-one"), &here.join("docker-compose.yml"), &[])
    );
}

#[test]
fn docker_and_containerlab_from_a_bare_folder_exit_1_without_a_call() {
    let bare = Bare::new("nothing");
    enter(&bare.0);

    for args in [
        &["docker", "ps"][..],
        &["containerlab", "inspect", "--no-sudo"][..],
    ] {
        let (code, runner) = nobs(args);

        assert_eq!(code, 1, "{args:?}");
        assert!(runner.calls().is_empty(), "{args:?}");
        let output = binary(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let stderr = stderr(&output);
        assert!(
            stderr.contains("nobs: no environment found from here"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn an_explicit_compose_file_needs_no_lab_folder() {
    let bare = Bare::new("explicit");
    enter(&bare.0);
    let file = fs::canonicalize(fixture_path("one-service/docker-compose.yml")).unwrap();

    let (code, runner) = nobs(&["docker", "ps", "-c", file.to_str().unwrap()]);

    assert_eq!(code, 0);
    assert_eq!(runner.calls()[0].args, compose_ps(None, &file, &[]));
}

#[test]
fn docker_network_needs_no_lab_folder() {
    let bare = Bare::new("network");
    enter(&bare.0);

    let (code, runner) = nobs(&["docker", "network", "ls"]);

    assert_eq!(code, 0);
    assert_eq!(runner.calls()[0].args, ["network", "ls"]);
}

#[test]
fn sonda_needs_no_lab_folder() {
    let bare = Bare::new("sonda");
    enter(&bare.0);

    let output = binary(&["sonda", "--server", &closed_port_url(), "health"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr(&output);
    assert!(stderr.contains("cannot reach"), "{stderr}");
    assert!(!stderr.contains("no environment"), "{stderr}");
}

#[test]
fn environment_list_from_a_bare_folder_prints_nothing() {
    let bare = Bare::new("environment-list");
    enter(&bare.0);

    let output = binary(&["environment", "list"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(output.stdout.is_empty());
}

#[test]
fn environment_names_the_environment_folder_from_a_bare_folder() {
    let bare = Bare::new("dir-environment");
    enter(&bare.0);
    let env_one = fs::canonicalize(fixture_path("env-one")).unwrap();

    let (code, runner) = nobs(&["--environment", env_one.to_str().unwrap(), "ps"]);

    assert_eq!(code, 0);
    assert_eq!(
        runner.calls()[0].args,
        compose_ps(Some("nobs-t-one"), &env_one.join("docker-compose.yml"), &[])
    );
}

#[test]
fn environment_naming_a_bare_folder_exits_1_and_names_it() {
    let bare = Bare::new("dir-bare");
    let here = enter(&bare.0);
    let named = here.to_str().unwrap();

    let (code, runner) = nobs(&["--environment", named, "docker", "ps"]);

    assert_eq!(code, 1);
    assert!(runner.calls().is_empty());
    let output = binary(&["--environment", named, "docker", "ps"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr(&output);
    assert!(
        stderr.contains(&format!("nobs: no environment at {named}")),
        "{stderr}"
    );
}

#[test]
fn short_e_names_the_environment_folder_like_environment() {
    let bare = Bare::new("short-e");
    enter(&bare.0);
    let env_one = fs::canonicalize(fixture_path("env-one")).unwrap();
    let named = env_one.to_str().unwrap();

    let (code, runner) = nobs(&["-e", named, "docker", "ps"]);
    let (long_code, long_runner) = nobs(&["--environment", named, "docker", "ps"]);

    assert_eq!(code, 0);
    assert_eq!(long_code, 0);
    assert_eq!(
        runner.calls()[0].args,
        compose_ps(Some("nobs-t-one"), &env_one.join("docker-compose.yml"), &[])
    );
    assert_eq!(runner.calls()[0].args, long_runner.calls()[0].args);
}

#[test]
fn the_old_dir_flag_is_refused_with_exit_2() {
    let bare = Bare::new("old-dir");
    enter(&bare.0);
    let env_one = fs::canonicalize(fixture_path("env-one")).unwrap();

    let output = binary(&["--dir", env_one.to_str().unwrap(), "docker", "ps"]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = stderr(&output);
    assert!(stderr.contains("unexpected argument '--dir'"), "{stderr}");
}

#[test]
fn an_empty_nobs_environment_counts_as_not_set() {
    let here = enter(&fixture_path("env-one/sub"));

    let output = binary_with(
        &["environment", "list"],
        &[("NOBS_ENVIRONMENT", Path::new(""))],
    );

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!(
            "nobs-t-one  Environment one  {}\n",
            here.parent().unwrap().display()
        )
    );
}

#[test]
fn the_old_nobs_dir_variable_is_ignored() {
    let bare = Bare::new("old-nobs-dir");
    enter(&bare.0);
    let env_one = fs::canonicalize(fixture_path("env-one")).unwrap();

    let output = binary_with(&["environment", "list"], &[("NOBS_DIR", &env_one)]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(output.stdout.is_empty());
}

#[test]
fn a_missing_scenario_compose_file_in_a_book_lab_exits_1_and_names_it() {
    let here = enter(&fixture_path("book-lab"));
    let file = here.join("chapters/ch9/docker-compose.yml");

    let (code, runner) = nobs(&["docker", "ps", "-s", "ch9"]);

    assert_eq!(code, 1);
    assert!(runner.calls().is_empty());
    let output = binary(&["docker", "ps", "-s", "ch9"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr(&output);
    assert!(
        stderr.contains(&format!("nobs: compose file not found: {}", file.display())),
        "{stderr}"
    );
}

#[test]
fn environment_list_with_environment_lists_the_named_environment_from_a_bare_folder() {
    let bare = Bare::new("environment-list-dir");
    enter(&bare.0);
    let env_one = fs::canonicalize(fixture_path("env-one")).unwrap();

    let output = binary(&[
        "--environment",
        env_one.to_str().unwrap(),
        "environment",
        "list",
    ]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("nobs-t-one  Environment one  {}\n", env_one.display())
    );
}

#[test]
fn environment_list_finds_a_folder_with_a_new_nobs_toml_and_names_it_after_the_folder() {
    let bare = Bare::new("environment-list-new");
    fs::create_dir_all(bare.0.join("packt")).unwrap();
    fs::write(
        bare.0.join("packt/nobs.toml"),
        "[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n",
    )
    .unwrap();
    let here = enter(&bare.0);

    let output = binary(&["environment", "list"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("packt  packt  {}\n", here.join("packt").display())
    );
}

#[test]
fn environment_list_prints_a_refused_folder_with_exit_0() {
    let bare = Bare::new("environment-list-refused");
    for (folder, text) in [
        ("old-lab", "kind = \"lab\"\n"),
        (
            "packt",
            "[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n",
        ),
    ] {
        fs::create_dir_all(bare.0.join(folder)).unwrap();
        fs::write(bare.0.join(folder).join("nobs.toml"), text).unwrap();
    }
    let here = enter(&bare.0);

    let output = binary(&["environment", "list"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!(
            "packt  packt  {here}/packt\n\
             old-lab  refused: kind: no longer used; nobs.toml now describes an environment  {here}/old-lab\n",
            here = here.display()
        )
    );
}

#[test]
fn environment_list_from_inside_an_environment_lists_it_once() {
    let here = enter(&fixture_path("env-one/sub"));

    let output = binary(&["environment", "list"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!(
            "nobs-t-one  Environment one  {}\n",
            here.parent().unwrap().display()
        )
    );
}

#[test]
fn environment_list_with_environment_naming_a_bare_folder_exits_1_and_names_it() {
    let bare = Bare::new("environment-list-dir-bare");
    let here = enter(&bare.0);
    let named = here.to_str().unwrap();

    let output = binary(&["--environment", named, "environment", "list"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr(&output);
    assert!(
        stderr.contains(&format!("nobs: no environment at {named}")),
        "{stderr}"
    );
}

#[test]
fn environment_list_stops_with_exit_1_on_a_bad_nobs_toml_found_upward() {
    let bare = Bare::new("environment-list-bad-toml");
    fs::write(
        bare.0.join("nobs.toml"),
        "colour = \"red\"\n[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n",
    )
    .unwrap();
    fs::create_dir_all(bare.0.join("sub")).unwrap();
    let here = enter(&bare.0.join("sub"));
    let file = here.parent().unwrap().join("nobs.toml");

    let output = binary(&["environment", "list"]);

    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(&format!("nobs: {}: colour: unknown key", file.display())),
        "{stderr}"
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn an_environment_command_with_environment_naming_a_bare_folder_exits_1_and_names_it() {
    let bare = Bare::new("dispatch-dir-bare");
    let here = enter(&bare.0);
    let named = here.to_str().unwrap();

    let (code, runner) = nobs(&["--environment", named, "ps"]);

    assert_eq!(code, 1);
    assert!(runner.calls().is_empty());
    let output = binary(&["--environment", named, "ps"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = stderr(&output);
    assert!(
        stderr.contains(&format!("nobs: no environment at {named}")),
        "{stderr}"
    );
}

#[test]
fn a_bad_nobs_toml_found_upward_stops_environment_commands_even_with_environment() {
    let bare = Bare::new("bad-toml-with-dir");
    fs::write(
        bare.0.join("nobs.toml"),
        "colour = \"red\"\n[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n",
    )
    .unwrap();
    fs::create_dir_all(bare.0.join("sub")).unwrap();
    let here = enter(&bare.0.join("sub"));
    let file = here.parent().unwrap().join("nobs.toml");
    let good = fs::canonicalize(fixture_path("env-one")).unwrap();
    let good = good.to_str().unwrap();

    for args in [
        &["--environment", good, "environment", "list"][..],
        &["--environment", good, "ps"][..],
    ] {
        let (code, runner) = nobs(args);

        assert_eq!(code, 1, "{args:?}");
        assert!(runner.calls().is_empty(), "{args:?}");
        let output = binary(args);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(
            stderr.contains(&format!("nobs: {}: colour: unknown key", file.display())),
            "{args:?}: {stderr}"
        );
    }
}
