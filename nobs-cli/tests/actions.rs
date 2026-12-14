#[path = "support/common.rs"]
mod common;

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use clap::{CommandFactory, Parser};
use common::fixture_path;
use nobs_cli::{Cli, Command};
use nobs_core::device::{PASSWORD, USER};
use nobs_core::locate::{locate, Kind, Located, Nodes};
use nobs_core::sot::Device;
use nobs_core::status::Urls;
use nobs_tui::actions::{arguments, Action, Ask, Row, Target, ACTIONS};
use nobs_tui::book::NodeRow;
use nobs_tui::shell::stacks;
use nobs_tui::{Shell, SondaTarget, Stack, StackKind, Start, Update, Workbench};

const DEVICE: &str = "srl1";
const INTERFACE: &str = "ethernet-1/1";
const TEXT: &str = "show version";
const CHAPTER: &str = "ch1";
const SUDO_NO_PROMPT: &str = "sudo-no-prompt";

fn model(lab: Located, stacks: Vec<Stack>) -> Shell {
    Shell::new(Start {
        nodes: lab.nodes(),
        topology: Some(lab.topology()),
        backend: Some(lab.environment().sot.backend),
        lab: Some(lab),
        stacks,
        sonda: SondaTarget {
            server: None,
            api_key: None,
        },
        home: Workbench::Services,
        chooser: false,
        source: None,
        source_error: None,
        source_service: None,
        urls: Urls::defaults(),
        program: PathBuf::from("nobs"),
        login: Arc::new(|name| match name {
            USER => Some("nobs-t-x".to_string()),
            PASSWORD => Some("nobs-t-not-a-secret".to_string()),
            _ => None,
        }),
    })
}

fn environment_model() -> Shell {
    let dir = fixture_path("env-one");
    let located = locate(&dir, Some(&dir)).unwrap();
    let Kind::Environment(environment) = &located.kind else {
        panic!("{} is not an environment", dir.display());
    };
    let found = vec![(
        environment.name.clone(),
        environment.title.clone(),
        dir.clone(),
    )];
    let stacks = stacks(Some(&located), found).unwrap();
    let mut model = model(located, stacks);
    model.apply(Update::Devices(Ok(vec![Device {
        name: DEVICE.to_string(),
        kind: None,
        site: None,
        role: None,
        asn: None,
        maintenance: false,
        interfaces: Vec::new(),
        sessions: Vec::new(),
    }])));
    model
}

fn book_model() -> Shell {
    let dir = fixture_path("book-lab");
    let located = locate(&dir, Some(&dir)).unwrap();
    let stacks = stacks(Some(&located), Vec::new()).unwrap();
    let mut model = model(located, stacks);
    model.apply(Update::Intended(vec![(
        DEVICE.to_string(),
        Ok("set / system information location nobs-t-x\n".to_string()),
        Some(nobs_core::device::Syntax::SrLinux),
    )]));
    model.apply(Update::Nodes(Ok(vec![NodeRow {
        name: DEVICE.to_string(),
        kind: "nokia_srlinux".to_string(),
        state: None,
    }])));
    model
}

fn stack_index(model: &Shell, kind: StackKind, name: Option<&str>) -> usize {
    model
        .stacks()
        .iter()
        .position(|stack| stack.kind == kind && name.is_none_or(|name| stack.name == name))
        .unwrap_or_else(|| panic!("no {kind:?} stack {name:?}"))
}

fn nodes_model(nodes: &[Nodes]) -> Shell {
    let dir = if nodes.contains(&Nodes::Project) {
        fixture_path("project-two-node")
    } else {
        fixture_path("labcli-example")
    };
    let located = locate(&dir, Some(&dir)).unwrap();
    let stacks = stacks(Some(&located), Vec::new()).unwrap();
    model(located, stacks)
}

fn command_line(action: &Action, environment: &Shell, book: &Shell) -> Vec<OsString> {
    let other;
    let (model, target) = match action.row {
        Row::Stack => (
            environment,
            Target::Stack(stack_index(environment, StackKind::Environment, None)),
        ),
        Row::Service => (environment, Target::Service("grafana".to_string())),
        Row::Device => (environment, Target::Device(DEVICE.to_string())),
        Row::Node => (book, Target::Device(DEVICE.to_string())),
        Row::EveryNode => (book, Target::Lab),
        Row::Interface => (
            book,
            Target::Interface {
                device: DEVICE.to_string(),
                interface: INTERFACE.to_string(),
            },
        ),
        Row::Chapter => (
            book,
            Target::Chapter(stack_index(book, StackKind::BookLab, Some(CHAPTER))),
        ),
        Row::Lab([Nodes::Chapters, ..]) => (book, Target::Lab),
        Row::Lab(nodes) => {
            other = nodes_model(nodes);
            (&other, Target::Lab)
        }
    };
    let mut args = arguments(action, &target, model)
        .unwrap_or_else(|| panic!("{} on {:?} builds no command", action.key, action.row));
    if action.ask == Ask::Text {
        args.push(OsString::from(TEXT));
    }
    args
}

fn environment_row(row: Row) -> bool {
    match row {
        Row::Stack | Row::Service | Row::Device => true,
        Row::Node | Row::EveryNode | Row::Interface | Row::Chapter | Row::Lab(_) => false,
    }
}

fn takes_sudo_no_prompt(action: &Action) -> bool {
    let root = Cli::command();
    let words = action.words();
    let subcommands = words.iter().filter(|word| !word.starts_with("--"));
    let command = subcommands.fold(&root, |command, word| {
        command
            .find_subcommand(word)
            .unwrap_or_else(|| panic!("{} names no subcommand {word}", action.key))
    });
    let takes = command
        .get_arguments()
        .any(|argument| argument.get_long() == Some(SUDO_NO_PROMPT));
    takes
}

#[test]
fn every_action_builds_a_command_line_that_nobs_itself_accepts() {
    let (environment, book) = (environment_model(), book_model());
    for action in &ACTIONS {
        let args = command_line(action, &environment, &book);
        let cli = Cli::try_parse_from([OsString::from("nobs")].iter().chain(&args))
            .unwrap_or_else(|error| panic!("{} {args:?}: {error}", action.key));
        if environment_row(action.row) {
            assert!(
                matches!(
                    cli.command,
                    Some(Command::Plain(_) | Command::Workshop { .. })
                ),
                "{} {args:?} is not a plain command of nobs",
                action.key
            );
        }
    }
}

fn example(path: &[&str]) -> Vec<OsString> {
    let root = Cli::command();
    let command = path.iter().fold(&root, |command, word| {
        command
            .find_subcommand(word)
            .unwrap_or_else(|| panic!("{path:?} names no subcommand {word}"))
    });
    let required = command
        .get_arguments()
        .filter(|argument| argument.is_required_set());
    let values = required.flat_map(|argument| {
        let value = match argument.get_id().as_str() {
            "action" => "create",
            _ => "x",
        };
        match argument.get_long() {
            Some(long) => vec![format!("--{long}"), value.to_string()],
            None => vec![value.to_string()],
        }
    });
    ["nobs"]
        .iter()
        .chain(path)
        .map(|word| word.to_string())
        .chain(values)
        .map(OsString::from)
        .collect()
}

fn leaves(command: &clap::Command, path: Vec<String>, found: &mut Vec<Vec<String>>) {
    let children: Vec<_> = command
        .get_subcommands()
        .filter(|child| child.get_name() != "help")
        .collect();
    if children.is_empty() {
        found.push(path);
        return;
    }
    for child in children {
        let mut longer = path.clone();
        longer.push(child.get_name().to_string());
        leaves(child, longer, found);
    }
}

#[test]
fn every_command_path_of_the_table_parses_with_nobs() {
    for entry in nobs_core::actions::ACTIONS {
        for path in entry.commands {
            let args = example(path);
            Cli::try_parse_from(&args).unwrap_or_else(|error| panic!("{args:?}: {error}"));
        }
    }
}

const READ_ONLY: &[&[&str]] = &[
    &["docker", "logs"],
    &["docker", "ps"],
    &["device", "render"],
    &["sonda", "health"],
    &["sonda", "ready"],
    &["sonda", "list"],
    &["sonda", "show"],
    &["sonda", "stats"],
    &["sonda", "metrics"],
    &["sonda", "version"],
    &["tui"],
    &["ps"],
    &["alerts"],
    &["devices"],
    &["workshop", "rca"],
    &["workshop", "evidence"],
    &["workshop", "page"],
    &["environment", "list"],
    &["environment", "show"],
    &["preflight"],
    &["action", "list"],
];

const TAKES_THE_KIND_OF_ITS_ACTION: &[&[&str]] = &[&["action", "run"]];

#[test]
fn every_subcommand_of_nobs_is_a_table_action_or_known_to_only_read() {
    let mut found = Vec::new();
    leaves(&Cli::command(), Vec::new(), &mut found);
    let classified: Vec<&[&str]> = nobs_core::actions::ACTIONS
        .iter()
        .flat_map(|entry| entry.commands.iter().copied())
        .chain(READ_ONLY.iter().copied())
        .chain(TAKES_THE_KIND_OF_ITS_ACTION.iter().copied())
        .collect();
    let unclassified: Vec<String> = found
        .iter()
        .filter(|path| !classified.iter().any(|known| *known == path.as_slice()))
        .map(|path| path.join(" "))
        .collect();
    assert_eq!(unclassified, Vec::<String>::new());
}

#[test]
fn every_action_passes_sudo_no_prompt_exactly_when_its_command_takes_it() {
    let (environment, book) = (environment_model(), book_model());
    let flag = OsString::from(format!("--{SUDO_NO_PROMPT}"));
    for action in &ACTIONS {
        let args = command_line(action, &environment, &book);
        let given = args.iter().filter(|arg| **arg == flag).count();
        let expected = usize::from(takes_sudo_no_prompt(action));
        assert_eq!(
            given, expected,
            "{} {args:?} passes --{SUDO_NO_PROMPT} {given} times",
            action.key
        );
    }
}
