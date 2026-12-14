use std::ffi::OsString;

use nobs_core::locate::{Kind, Nodes};

use nobs_core::environment::Allow;

use crate::shell::{check_folder, external, Model, Need, Stack, StackKind, Workbench};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Stack,
    Service,
    Device,
    Node,
    EveryNode,
    Interface,
    Chapter,
    Lab(&'static [Nodes]),
}

pub(crate) const NODE_DEVICE: &[Need] = &[Need::LabNodes, Need::Devices];

impl Row {
    pub(crate) fn needs(self) -> Vec<Need> {
        match self {
            Row::Stack | Row::Service => vec![Need::EnvironmentStack],
            Row::Device => vec![Need::InfrahubSource, Need::Devices],
            Row::Node | Row::Interface => NODE_DEVICE.to_vec(),
            Row::EveryNode => vec![Need::LabNodes],
            Row::Chapter => vec![Need::Nodes(&[Nodes::Chapters]), Need::Chapters],
            Row::Lab(nodes) => vec![Need::Nodes(nodes)],
        }
    }

    fn lab_needs(self) -> Vec<Need> {
        self.needs()
            .into_iter()
            .filter(|need| matches!(need, Need::LabNodes | Need::Nodes(_)))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    No,
    Yes,
    Saying(&'static str),
    Text,
    Push,
    Flap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandsBack {
    Nothing,
    Lines,
    Folder,
}

#[derive(Debug)]
pub struct Action {
    pub key: char,
    pub workbench: Workbench,
    pub row: Row,
    pub words: &'static [&'static str],
    pub hint: &'static str,
    pub ask: Ask,
    pub sudo: bool,
    pub hands_back: HandsBack,
    pub login: bool,
    pub writes: bool,
}

const OTHER_CHAPTERS_DOWN: &str = "takes the other chapters' services down";
pub(crate) const SAVE: &str = "--save";
pub(crate) const EXEC: &[&str] = &["exec"];
const WITH_NODES: &[Nodes] = &[Nodes::Project, Nodes::Topology];

pub const ACTIONS: [Action; 26] = [
    Action {
        key: 'u',
        workbench: Workbench::Services,
        row: Row::Stack,
        words: &["up"],
        hint: "up",
        ask: Ask::Yes,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'd',
        workbench: Workbench::Services,
        row: Row::Stack,
        words: &["down"],
        hint: "down",
        ask: Ask::Yes,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'X',
        workbench: Workbench::Services,
        row: Row::Stack,
        words: &["destroy"],
        hint: "destroy",
        ask: Ask::Saying("removes the stack's volumes"),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'R',
        workbench: Workbench::Services,
        row: Row::Stack,
        words: &["workshop", "reset"],
        hint: "reset",
        ask: Ask::Saying("clears silences, maintenance and cascade scenarios"),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'p',
        workbench: Workbench::Services,
        row: Row::Stack,
        words: &["workshop", "preflight"],
        hint: "preflight",
        ask: Ask::Saying("flaps srl1, leaves it in maintenance and can take 13 minutes"),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 's',
        workbench: Workbench::Services,
        row: Row::Stack,
        words: &["status"],
        hint: "status",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: false,
    },
    Action {
        key: 'b',
        workbench: Workbench::Services,
        row: Row::Service,
        words: &["restart"],
        hint: "restart",
        ask: Ask::Yes,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 't',
        workbench: Workbench::Services,
        row: Row::Service,
        words: EXEC,
        hint: "shell",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'm',
        workbench: Workbench::Devices,
        row: Row::Device,
        words: &["maintenance"],
        hint: "maintenance",
        ask: Ask::Yes,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'g',
        workbench: Workbench::Devices,
        row: Row::Node,
        words: &["device", "fetch"],
        hint: "fetch",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Lines,
        login: true,
        writes: false,
    },
    Action {
        key: 's',
        workbench: Workbench::Devices,
        row: Row::Node,
        words: &["device", "run"],
        hint: "run",
        ask: Ask::Text,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: true,
        writes: true,
    },
    Action {
        key: 'G',
        workbench: Workbench::Devices,
        row: Row::EveryNode,
        words: &["device", "check"],
        hint: "check all",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Folder,
        login: true,
        writes: false,
    },
    Action {
        key: 'D',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        words: &["lab", "deploy"],
        hint: "deploy",
        ask: Ask::Saying(OTHER_CHAPTERS_DOWN),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'X',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        words: &["lab", "destroy"],
        hint: "destroy",
        ask: Ask::Saying("removes the chapter's volumes, every node and the other chapters' services"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'P',
        workbench: Workbench::Lab,
        row: Row::Lab(&[Nodes::Chapters]),
        words: &["lab", "purge"],
        hint: "purge",
        ask: Ask::Saying("takes every scenario down and removes their volumes"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'R',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        words: &["lab", "prepare"],
        hint: "prepare",
        ask: Ask::Saying("takes every scenario down first"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'U',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        words: &["lab", "update"],
        hint: "update",
        ask: Ask::Saying(
            "recreates every service of the chapter and its unnamed volumes, and takes the other chapters' services down",
        ),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'B',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        words: &["lab", "rebuild"],
        hint: "rebuild",
        ask: Ask::Saying(OTHER_CHAPTERS_DOWN),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'S',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        words: &["lab", "show"],
        hint: "show",
        ask: Ask::No,
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: false,
    },
    Action {
        key: 'D',
        workbench: Workbench::Lab,
        row: Row::Lab(&[Nodes::Project]),
        words: &["project", "deploy"],
        hint: "deploy",
        ask: Ask::Saying("writes the files under containerlab/ first"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'D',
        workbench: Workbench::Lab,
        row: Row::Lab(&[Nodes::Topology]),
        words: &["containerlab", "deploy"],
        hint: "deploy",
        ask: Ask::Yes,
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'X',
        workbench: Workbench::Lab,
        row: Row::Lab(WITH_NODES),
        words: &["containerlab", "destroy"],
        hint: "destroy",
        ask: Ask::Saying("removes every node of the lab"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'R',
        workbench: Workbench::Lab,
        row: Row::Lab(&[Nodes::Project]),
        words: &["project", "render"],
        hint: "render",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: true,
    },
    Action {
        key: 'S',
        workbench: Workbench::Lab,
        row: Row::Lab(WITH_NODES),
        words: &["containerlab", "inspect"],
        hint: "show",
        ask: Ask::No,
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
        writes: false,
    },
    Action {
        key: 'P',
        workbench: Workbench::Devices,
        row: Row::Node,
        words: &["device", "push", "--yes"],
        hint: "push",
        ask: Ask::Push,
        sudo: false,
        hands_back: HandsBack::Folder,
        login: true,
        writes: true,
    },
    Action {
        key: 'F',
        workbench: Workbench::Devices,
        row: Row::Interface,
        words: &["device", "flap", "--yes"],
        hint: "flap",
        ask: Ask::Flap,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: true,
        writes: true,
    },
];

pub(crate) const ENVIRONMENT: &str = "needs an environment with a nobs.toml";
pub(crate) const SOURCE_DEVICE: &str = "needs a device listed in the source of truth";
pub(crate) const LAB_NODES: &str = "needs a lab with nodes that nobs reaches over SSH";
pub(crate) const INTENDED: &str = "needs intended config for this device from the source of truth";
pub(crate) const DRIVER: &str = "needs a device of a kind nobs has a driver for";
pub(crate) const CHAPTER: &str = "needs a chapter of a book lab";
pub(crate) const LAB_FOLDER: &str = "needs a lab folder that nobs found";
pub(crate) const SCENARIO: &str = "needs a scenario selected in the list";
pub(crate) const WRITES_DENIED: &str =
    "needs an environment that allows writes; its nobs.toml sets [actions] write = \"deny\"";

pub(crate) fn need_text(action: &Action, target: Option<&Target>, model: &Model) -> &'static str {
    let environment = model
        .located()
        .is_some_and(|lab| matches!(lab.kind, Kind::Environment(_)));
    let lab = model.located().is_some() && fits(action, model);
    let denied = model
        .stacks()
        .get(model.selected_stack())
        .is_some_and(writes_denied);
    match action.row {
        Row::Stack => ENVIRONMENT,
        Row::Service if action.words == EXEC && denied => WRITES_DENIED,
        Row::Service => ENVIRONMENT,
        Row::Device if environment => SOURCE_DEVICE,
        Row::Device => ENVIRONMENT,
        Row::Node if lab && action.ask == Ask::Push && target.is_some() => INTENDED,
        Row::Interface if lab => DRIVER,
        Row::Node | Row::Interface | Row::EveryNode => LAB_NODES,
        Row::Chapter => CHAPTER,
        Row::Lab(_) => LAB_FOLDER,
    }
}

pub(crate) fn fits(action: &Action, model: &Model) -> bool {
    model.has(&action.row.lab_needs())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Stack(usize),
    Service(String),
    Device(String),
    Interface { device: String, interface: String },
    Chapter(usize),
    Lab,
}

impl Target {
    pub(crate) fn device(&self) -> Option<&str> {
        match self {
            Target::Device(name) | Target::Interface { device: name, .. } => Some(name),
            _ => None,
        }
    }
}

fn command_words(action: &Action) -> impl Iterator<Item = Vec<OsString>> {
    action
        .words
        .iter()
        .copied()
        .chain(action.sudo.then_some("--sudo-no-prompt"))
        .map(|word| vec![OsString::from(word)])
}

fn pair(flag: &str, value: impl Into<OsString>) -> Vec<OsString> {
    vec![OsString::from(flag), value.into()]
}

pub fn arguments(action: &Action, target: &Target, model: &Model) -> Option<Vec<OsString>> {
    pieces(action, target, model).map(|pieces| flat(&pieces))
}

pub(crate) fn flat(pieces: &[Vec<OsString>]) -> Vec<OsString> {
    pieces.concat()
}

pub(crate) fn pieces(
    action: &Action,
    target: &Target,
    model: &Model,
) -> Option<Vec<Vec<OsString>>> {
    let words = command_words(action);
    let (dir, args): (OsString, Vec<Vec<OsString>>) = match (action.row, target) {
        (Row::Stack, Target::Stack(index)) => {
            let stack = model
                .stacks()
                .get(*index)
                .filter(|stack| stack.kind == StackKind::Environment)?;
            (stack.path.clone().into(), words.collect())
        }
        (Row::Service, Target::Service(name)) => {
            let stack = model
                .stacks()
                .get(model.selected_stack())
                .filter(|stack| matches!(stack.kind, StackKind::Environment | StackKind::BookLab))
                .filter(|stack| !external(stack))
                .filter(|stack| action.words != EXEC || !writes_denied(stack))?;
            let chapter = (stack.kind == StackKind::BookLab).then(|| pair("-s", &stack.name));
            let docker = chapter.as_ref().map(|_| vec![OsString::from("docker")]);
            let shell = (action.words == EXEC).then(|| vec![OsString::from("sh")]);
            let args = docker
                .into_iter()
                .chain(words)
                .chain(chapter)
                .chain([vec![OsString::from(name)]])
                .chain(shell)
                .collect();
            (stack.path.clone().into(), args)
        }
        (Row::Device, Target::Device(name)) => {
            let lab = model
                .located()
                .filter(|lab| matches!(lab.kind, Kind::Environment(_)))?;
            let device = model.devices().iter().find(|device| device.name == *name)?;
            let flag = if device.maintenance {
                "--clear"
            } else {
                "--state"
            };
            let args = words
                .chain([pair("-d", name), vec![OsString::from(flag)]])
                .collect();
            (lab.dir.clone().into(), args)
        }
        (Row::Node, Target::Device(name)) => {
            let lab = model
                .located()
                .filter(|_| fits(action, model))
                .filter(|_| action.ask != Ask::Push || model.intended_text(name).is_some())?;
            let args = words.chain([vec![OsString::from(name)]]).collect();
            (lab.dir.clone().into(), args)
        }
        (Row::Interface, Target::Interface { device, interface }) => {
            let lab = model
                .located()
                .filter(|_| fits(action, model) && model.has_driver(device))?;
            let args = words
                .chain([
                    vec![OsString::from(device)],
                    vec![OsString::from(interface)],
                ])
                .collect();
            (lab.dir.clone().into(), args)
        }
        (Row::EveryNode, Target::Lab) => {
            let lab = model.located().filter(|_| fits(action, model))?;
            (lab.dir.clone().into(), words.collect())
        }
        (Row::Chapter, Target::Chapter(index)) => {
            let stack = model
                .stacks()
                .get(*index)
                .filter(|stack| stack.kind == StackKind::BookLab)?;
            let args = words.chain([pair("-s", &stack.name)]).collect();
            (stack.path.clone().into(), args)
        }
        (Row::Lab(_), Target::Lab) => {
            let lab = model.located().filter(|_| fits(action, model))?;
            (lab.dir.clone().into(), words.collect())
        }
        _ => return None,
    };
    let save = (action.hands_back == HandsBack::Folder).then(|| pair(SAVE, check_folder()));
    Some(
        [pair("--environment", dir)]
            .into_iter()
            .chain(args)
            .chain(save)
            .collect(),
    )
}

fn writes_denied(stack: &Stack) -> bool {
    stack
        .environment
        .as_ref()
        .is_some_and(|environment| environment.actions.write == Allow::Deny)
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyCode;

    use super::*;
    use crate::shell::tests::{fixture, nodes_model, stack, start};
    use crate::shell::WORKBENCHES;

    const GLOBAL_KEYS: [KeyCode; 15] = [
        KeyCode::Char('a'),
        KeyCode::Char(' '),
        KeyCode::Char('q'),
        KeyCode::Char('?'),
        KeyCode::Char('x'),
        KeyCode::Char('o'),
        KeyCode::Char('r'),
        KeyCode::Tab,
        KeyCode::BackTab,
        KeyCode::Esc,
        KeyCode::Left,
        KeyCode::Char('h'),
        KeyCode::Enter,
        KeyCode::Right,
        KeyCode::Char('l'),
    ];

    fn fixed_keys(workbench: Workbench) -> Vec<KeyCode> {
        let own: &[KeyCode] = match workbench {
            Workbench::Services => &[
                KeyCode::Char('['),
                KeyCode::Char(']'),
                KeyCode::Char('j'),
                KeyCode::Char('k'),
                KeyCode::Up,
                KeyCode::Down,
                KeyCode::Char('/'),
                KeyCode::Enter,
                KeyCode::Char('n'),
                KeyCode::Char('f'),
            ],
            Workbench::Devices => &[
                KeyCode::Char('['),
                KeyCode::Char(']'),
                KeyCode::Char('j'),
                KeyCode::Char('k'),
                KeyCode::Up,
                KeyCode::Down,
                KeyCode::Char('/'),
                KeyCode::Enter,
                KeyCode::Char('-'),
                KeyCode::Char('+'),
                KeyCode::Char('f'),
            ],
            Workbench::Lab => &[
                KeyCode::Char('j'),
                KeyCode::Char('k'),
                KeyCode::Up,
                KeyCode::Down,
                KeyCode::Char('f'),
            ],
            Workbench::Observability => &[
                KeyCode::Char('j'),
                KeyCode::Char('k'),
                KeyCode::Up,
                KeyCode::Down,
                KeyCode::Char('/'),
                KeyCode::Enter,
            ],
        };
        let switch = ('1'..='9').take(WORKBENCHES.len()).map(KeyCode::Char);
        GLOBAL_KEYS
            .iter()
            .chain(own)
            .copied()
            .chain(switch)
            .collect()
    }

    #[test]
    fn every_action_says_what_it_needs_in_plain_words() {
        let model = Model::new(start(vec![stack("a", &[])]));
        for action in ACTIONS.iter().chain([&crate::terminal::SHELL]) {
            let text = need_text(action, None, &model);

            assert!(text.starts_with("needs "), "{}: {text}", action.key);
            assert_ne!(text, "cannot run here");
        }
    }

    #[test]
    fn only_status_fetch_check_all_show_and_typing_in_the_terminal_only_read() {
        let reads: Vec<&[&str]> = ACTIONS
            .iter()
            .chain([&crate::terminal::SHELL])
            .filter(|action| !action.writes)
            .map(|action| action.words)
            .collect();
        let shell = crate::terminal::SHELL.words;
        assert_eq!(
            reads,
            [
                &["status"][..],
                &["device", "fetch"],
                &["device", "check"],
                &["lab", "show"],
                &["containerlab", "inspect"],
                shell,
            ]
        );
    }

    #[test]
    fn each_workbench_has_unique_action_keys_in_each_lab_that_no_fixed_key_of_it_uses() {
        let labs = [
            ("no lab", Model::new(start(vec![stack("a", &[])]))),
            ("book-lab", nodes_model(&fixture("book-lab"))),
            (
                "project-two-node",
                nodes_model(&fixture("project-two-node")),
            ),
            ("labcli-example", nodes_model(&fixture("labcli-example"))),
        ];
        for workbench in WORKBENCHES {
            let fixed = fixed_keys(workbench);
            for (lab, model) in &labs {
                let mut seen = Vec::new();
                for action in ACTIONS
                    .iter()
                    .filter(|action| action.workbench == workbench && fits(action, model))
                {
                    assert!(
                        !seen.contains(&action.key),
                        "{workbench:?} in {lab:?} has two actions on {}",
                        action.key
                    );
                    assert!(
                        !fixed.contains(&KeyCode::Char(action.key)),
                        "{workbench:?} reads {} as a fixed key",
                        action.key
                    );
                    seen.push(action.key);
                }
            }
        }
    }
}
