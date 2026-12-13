use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

#[path = "support/tree.rs"]
mod tree;

use clap::CommandFactory;
use nobs_cli::Cli;
use tree::commands;

const SURFACE: &str = include_str!("surface.txt");

#[test]
fn every_command_and_flag_of_the_tree_is_in_surface_txt_in_tree_order() {
    let actual = surface();
    if actual == SURFACE {
        return;
    }
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("surface.txt");
    std::fs::write(&path, &actual).unwrap();
    panic!(
        "the command tree differs from tests/surface.txt; the tree of the code is in {}\nonly in tests/surface.txt:\n{}\nonly in the code:\n{}",
        path.display(),
        lines_only_in(SURFACE, &actual).join("\n"),
        lines_only_in(&actual, SURFACE).join("\n"),
    );
}

fn surface() -> String {
    let mut lines = Vec::new();
    let mut root = Cli::command();
    root.build();
    for (path, command) in commands(&root, "nobs") {
        lines.push(path.clone());
        lines.extend(
            command
                .get_all_aliases()
                .map(|alias| format!("{path} alias {alias}")),
        );
        if command.is_hide_set() {
            lines.push(format!("{path} hidden"));
        }
        for argument in command.get_arguments() {
            let line = format!("{path} {}", names(argument));
            lines.push(line.clone());
            for value in argument.get_possible_values() {
                lines.extend(
                    value
                        .get_name_and_aliases()
                        .map(|word| format!("{line} value {word}")),
                );
            }
        }
    }
    lines.join("\n") + "\n"
}

fn names(argument: &clap::Arg) -> String {
    let mut names: Vec<String> = argument
        .get_long()
        .into_iter()
        .map(|long| format!("--{long}"))
        .collect();
    names.extend(
        argument
            .get_all_aliases()
            .into_iter()
            .flatten()
            .map(|alias| format!("--{alias}")),
    );
    names.extend(argument.get_short().map(|short| format!("-{short}")));
    names.extend(
        argument
            .get_all_short_aliases()
            .into_iter()
            .flatten()
            .map(|short| format!("-{short}")),
    );
    if names.is_empty() {
        names.push(format!("<{}>", argument.get_id()));
    }
    if argument.is_hide_set() {
        names.push("hidden".to_string());
    }
    names.join(" ")
}

fn lines_only_in<'a>(text: &'a str, other: &str) -> Vec<&'a str> {
    let other: HashSet<&str> = other.lines().collect();
    text.lines().filter(|line| !other.contains(line)).collect()
}

#[test]
fn the_rm_help_never_says_netobs() {
    let help = help(&["docker", "rm"]);
    assert!(!help.contains("netobs"), "{help}");
}

#[test]
fn the_device_help_pages_give_their_about_texts_and_value_words() {
    let root = help(&[]);
    assert!(
        root.contains(
            "Commands for the devices of a lab: fetch, run, shell, render, push, flap and check"
        ),
        "{root}"
    );

    let group = help(&["device"]);
    for words in [
        "Print the running configuration of a device, one set line per setting",
        "Run one command on a device and print its answer",
        "Open a shell on a device in this terminal, until the shell ends",
        "Print the intended configuration of a device, from the lab's template",
    ] {
        assert!(group.contains(words), "{group}");
    }

    let run = help(&["device", "run"]);
    for words in [
        "<NAME>     Node name in the lab's topology file",
        "<COMMAND>  The command, as one quoted text",
    ] {
        assert!(run.contains(words), "{run}");
    }

    let shell = help(&["device", "shell"]);
    assert!(
        shell.contains("<NAME>  Node name in the lab's topology file"),
        "{shell}"
    );
}

#[test]
fn the_device_check_help_gives_its_about_and_the_save_flag_words() {
    let group = help(&["device"]);
    assert!(
        group.contains(
            "check   Fetch every device in turn and say which ones lack intended lines; ends with 1 when a device differs or fails"
        ),
        "{group}"
    );

    let check = help(&["device", "check"]);
    assert!(
        check.contains(
            "--save <FOLDER>       Also write each configuration nobs fetches, or why the fetch failed, to a file in this folder; the folder must not exist"
        ),
        "{check}"
    );
}

#[test]
fn the_docker_and_up_help_pages_show_the_negated_flags() {
    let ps = help(&["docker", "ps"]);
    assert!(
        ps.contains("--no-verbose          Let Docker Compose print as usual; this is the default"),
        "{ps}"
    );

    let workshop = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/fixtures/workshop-one"
    );
    let up = help(&["--environment", workshop, "up"]);
    assert!(
        up.contains(
            "--no-build            Start without rebuilding the images; this is the default"
        ),
        "{up}"
    );
}

#[test]
fn the_destroy_help_never_says_deploy() {
    let help = help(&["containerlab", "destroy"]);
    assert!(!help.contains("Deploy"), "{help}");
}

#[test]
fn no_containerlab_help_page_says_show_netobs_or_labcli() {
    let pages: [&[&str]; 5] = [
        &[],
        &["containerlab"],
        &["containerlab", "deploy"],
        &["containerlab", "destroy"],
        &["containerlab", "inspect"],
    ];

    for page in pages {
        let help = help(page);
        for word in ["show", "netobs", "labcli"] {
            assert!(!help.contains(word), "{page:?}: {word}\n{help}");
        }
    }
}

#[test]
fn the_root_help_gives_the_about_texts_of_setup_and_preflight() {
    let help = help(&[]);
    assert!(
        help.contains("Check that this machine can run an environment"),
        "{help}"
    );
    assert!(
        help.contains(
            "Check this machine, then create the .env file of this environment, or of every environment nobs finds nearby"
        ),
        "{help}"
    );
}

#[test]
fn the_root_help_lists_the_plain_commands_and_the_workshop_group() {
    let help = help(&[]);
    for words in [
        "up              Start the environment in the background and print its addresses",
        "sot             Fill the source of truth of the environment: load the data, or apply a schema",
        "workshop        The workshop's own commands: rca, evidence, cycle, page, try-it, reset and preflight",
        "environment     The environments nobs can find",
    ] {
        assert!(help.contains(words), "{words}\n{help}");
    }
}

#[test]
fn no_help_page_of_a_plain_command_says_workshop() {
    let plain: [&[&str]; 18] = [
        &["up"],
        &["down"],
        &["destroy"],
        &["restart"],
        &["ps"],
        &["logs"],
        &["exec"],
        &["build"],
        &["status"],
        &["alerts"],
        &["silences"],
        &["devices"],
        &["maintenance"],
        &["flap-interface"],
        &["incident"],
        &["scenarios"],
        &["sot", "load"],
        &["sot", "schema"],
    ];
    for page in plain {
        let help = help(page).replace("[default: WorkshopDevice]", "");
        assert!(
            !help.to_lowercase().contains("workshop"),
            "{page:?}\n{help}"
        );
    }
}

#[test]
fn the_root_help_ends_with_the_options_and_names_workshop_only_in_its_group_line() {
    let bare = Path::new(env!("CARGO_TARGET_TMPDIR")).join("root-help-bare");
    std::fs::create_dir_all(&bare).unwrap();
    let workshop = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/workshop-one");

    for folder in [bare, workshop] {
        let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
            .arg("--help")
            .current_dir(&folder)
            .env_remove("NOBS_ENVIRONMENT")
            .output()
            .unwrap();
        let help = String::from_utf8(output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(0), "{folder:?}");
        assert!(
            help.ends_with("  -V, --version             Print version\n"),
            "{folder:?}\n{help}"
        );
        let naming: Vec<&str> = help
            .lines()
            .filter(|line| line.to_lowercase().contains("workshop"))
            .collect();
        assert_eq!(
            naming,
            ["  workshop        The workshop's own commands: rca, evidence, cycle, page, try-it, reset and preflight"],
            "{folder:?}"
        );
    }
}

fn help(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_nobs"))
        .args(args)
        .arg("--help")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0), "{args:?}");
    String::from_utf8(output.stdout).unwrap()
}
