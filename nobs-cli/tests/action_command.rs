use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SMALL: &str = "[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n";

struct Lab(PathBuf);

impl Lab {
    fn new(name: &str, settings: &str) -> Lab {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("action-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("nobs.toml"), format!("{SMALL}{settings}")).unwrap();
        Lab(dir)
    }

    fn nobs(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nobs"))
            .args(args)
            .current_dir(&self.0)
            .env_remove("NOBS_ENVIRONMENT")
            .output()
            .unwrap()
    }

    fn toml(&self) -> String {
        self.0.join("nobs.toml").display().to_string()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rows(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

fn row<'a>(rows: &'a [String], name: &str) -> &'a str {
    rows.iter()
        .find(|row| row.starts_with(&format!("{name} ")))
        .unwrap_or_else(|| panic!("no row {name} in {rows:?}"))
}

#[test]
fn the_list_of_a_simulated_environment_shows_the_simulated_way_and_asks_first_for_a_write() {
    let lab = Lab::new("list-simulated", "[actions]\nwrite = \"ask\"\n");
    let output = lab.nobs(&["action", "list"]);
    assert_eq!(output.status.code(), Some(0));
    let rows = rows(&output);
    assert_eq!(rows[0], "NAME KIND ON WAYS HERE");
    assert_eq!(rows.len(), 1 + nobs_core::actions::ACTIONS.len());
    assert_eq!(
        row(&rows, "flap"),
        "flap write interface simulated asks first"
    );
    assert_eq!(
        row(&rows, "workshop-preflight"),
        "workshop-preflight write environment simulated, api all asks first"
    );
    assert_eq!(
        row(&rows, "fetch"),
        "fetch read device none no: needs a topology"
    );
}

#[test]
fn the_list_of_a_local_environment_runs_a_write_and_asks_first_for_a_confirm_action() {
    let lab = Lab::new("list-local", "");
    let output = lab.nobs(&["action", "list"]);
    assert_eq!(output.status.code(), Some(0));
    let rows = rows(&output);
    assert_eq!(
        row(&rows, "incident"),
        "incident write interface simulated yes"
    );
    assert_eq!(row(&rows, "flap"), "flap write interface simulated yes");
    assert_eq!(
        row(&rows, "workshop-preflight"),
        "workshop-preflight write environment simulated, api all asks first"
    );
}

#[test]
fn the_list_of_an_ssh_environment_shows_the_ssh_way_the_deny_line_and_the_needs() {
    let lab = Lab::new("list-ssh", "[devices]\nreach = \"ssh\"\n");
    let output = lab.nobs(&["action", "list"]);
    assert_eq!(output.status.code(), Some(0));
    let rows = rows(&output);
    let denied = format!(
        "no: denied by nobs.toml: [devices] reach = \"ssh\" and no [actions] block ({})",
        lab.toml()
    );
    assert_eq!(
        row(&rows, "flap"),
        format!("flap write interface ssh {denied}")
    );
    assert_eq!(
        row(&rows, "fetch"),
        "fetch read device ssh no: needs a topology"
    );
    assert_eq!(row(&rows, "status"), "status read environment api all yes");
}

#[test]
fn an_option_of_the_parent_command_given_after_the_name_reaches_the_parent() {
    let lab = Lab::new("parent-option", "[actions]\nwrite = \"allow\"\n");
    let short = lab.nobs(&["project", "--project", "nobs-t-missing.yml", "render"]);
    let run = lab.nobs(&[
        "action",
        "run",
        "project-render",
        "--project",
        "nobs-t-missing.yml",
    ]);
    assert_eq!(run.status.code(), short.status.code());
    assert_eq!(run.stderr, short.stderr);
    assert!(String::from_utf8_lossy(&run.stderr).contains("nobs-t-missing.yml"));
}

#[test]
fn a_flap_without_its_target_names_action_run_and_how_to_find_the_names() {
    let lab = Lab::new("flap-no-target", "");
    let output = lab.nobs(&["action", "run", "flap"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "Usage: nobs action run flap <device> <interface>\nnobs devices lists the devices; the screen (nobs) lists the interfaces of a device in its interfaces tab\n"
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn an_unknown_action_names_the_list() {
    let lab = Lab::new("unknown", "");
    let output = lab.nobs(&["action", "run", "nobs-t-none"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "nobs: no action nobs-t-none; nobs action list shows them\n"
    );
}
