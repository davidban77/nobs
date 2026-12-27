use std::ffi::OsString;

use nobs_core::environment::Reach;
use nobs_core::locate::{Kind, Nodes};

use nobs_core::actions::{self as table, Verdict};

use crate::shell::{check_folder, runs_service_actions, Model, Need, StackKind, Workbench};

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
const FLAPPED_DEVICE: &[Need] = &[
    Need::AnyOf(&[Need::LabNodes, Need::SimulatedDevices]),
    Need::Devices,
];

impl Row {
    pub(crate) fn needs(self) -> Vec<Need> {
        match self {
            Row::Stack | Row::Service => vec![Need::EnvironmentStack],
            Row::Device => vec![Need::InfrahubSource, Need::Devices],
            Row::Node => NODE_DEVICE.to_vec(),
            Row::Interface => FLAPPED_DEVICE.to_vec(),
            Row::EveryNode => vec![Need::LabNodes],
            Row::Chapter => vec![Need::Nodes(&[Nodes::Chapters]), Need::Chapters],
            Row::Lab(nodes) => vec![Need::Nodes(nodes)],
        }
    }

    fn lab_needs(self) -> Vec<Need> {
        self.needs()
            .into_iter()
            .filter(|need| matches!(need, Need::LabNodes | Need::Nodes(_) | Need::AnyOf(_)))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    No,
    Yes,
    Always,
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
    pub name: &'static str,
    pub flags: &'static [&'static str],
    pub hint: &'static str,
    pub ask: Ask,
    pub sudo: bool,
    pub hands_back: HandsBack,
    pub login: bool,
}

impl Action {
    pub fn entry(&self) -> &'static table::Action {
        table::action(self.name).unwrap_or_else(|| panic!("no action {} in the table", self.name))
    }

    pub fn words(&self) -> Vec<&'static str> {
        [self.entry().commands[0], self.flags].concat()
    }

    pub fn writes(&self) -> bool {
        self.entry().kind == table::Kind::Write
    }
}

const OTHER_CHAPTERS_DOWN: &str = "takes the other chapters' services down";
pub(crate) const SAVE: &str = "--save";
pub(crate) const YES: &str = "--yes";
pub(crate) const EXEC: &[&str] = &["exec"];
pub(crate) const FLAP_SIMULATED: &[&str] = &["flap-interface"];
const WITH_NODES: &[Nodes] = &[Nodes::Project, Nodes::Topology];

pub const ACTIONS: [Action; 26] = [
    Action {
        key: 'u',
        workbench: Workbench::Services,
        row: Row::Stack,
        name: "up",
        flags: &[],
        hint: "up",
        ask: Ask::Yes,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'd',
        workbench: Workbench::Services,
        row: Row::Stack,
        name: "down",
        flags: &[],
        hint: "down",
        ask: Ask::Always,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'X',
        workbench: Workbench::Services,
        row: Row::Stack,
        name: "destroy",
        flags: &[],
        hint: "destroy",
        ask: Ask::Saying("removes the environment's volumes"),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'R',
        workbench: Workbench::Services,
        row: Row::Stack,
        name: "reset",
        flags: &[],
        hint: "reset",
        ask: Ask::Saying("clears silences, maintenance and flap scenarios"),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'p',
        workbench: Workbench::Services,
        row: Row::Stack,
        name: "workshop-preflight",
        flags: &[],
        hint: "preflight",
        ask: Ask::Saying("flaps srl1, leaves it in maintenance and can take 13 minutes"),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 's',
        workbench: Workbench::Services,
        row: Row::Stack,
        name: "status",
        flags: &[],
        hint: "status",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'b',
        workbench: Workbench::Services,
        row: Row::Service,
        name: "restart",
        flags: &[],
        hint: "restart",
        ask: Ask::Yes,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 't',
        workbench: Workbench::Services,
        row: Row::Service,
        name: "exec",
        flags: &[],
        hint: "shell",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'm',
        workbench: Workbench::Devices,
        row: Row::Device,
        name: "maintenance",
        flags: &[],
        hint: "maintenance",
        ask: Ask::Yes,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'g',
        workbench: Workbench::Devices,
        row: Row::Node,
        name: "fetch",
        flags: &[],
        hint: "fetch",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Lines,
        login: true,
    },
    Action {
        key: 's',
        workbench: Workbench::Devices,
        row: Row::Node,
        name: "run",
        flags: &[],
        hint: "run",
        ask: Ask::Text,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: true,
    },
    Action {
        key: 'G',
        workbench: Workbench::Devices,
        row: Row::EveryNode,
        name: "check",
        flags: &[],
        hint: "check all",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Folder,
        login: true,
    },
    Action {
        key: 'D',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        name: "lab-deploy",
        flags: &[],
        hint: "deploy",
        ask: Ask::Saying(OTHER_CHAPTERS_DOWN),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'X',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        name: "lab-destroy",
        flags: &[],
        hint: "destroy",
        ask: Ask::Saying("removes the chapter's volumes, every node and the other chapters' services"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'P',
        workbench: Workbench::Lab,
        row: Row::Lab(&[Nodes::Chapters]),
        name: "lab-purge",
        flags: &[],
        hint: "purge",
        ask: Ask::Saying("takes every scenario down and removes their volumes"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'R',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        name: "lab-prepare",
        flags: &[],
        hint: "prepare",
        ask: Ask::Saying("takes every scenario down first"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'U',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        name: "lab-update",
        flags: &[],
        hint: "update",
        ask: Ask::Saying(
            "recreates every service of the chapter and its unnamed volumes, and takes the other chapters' services down",
        ),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'B',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        name: "lab-rebuild",
        flags: &[],
        hint: "rebuild",
        ask: Ask::Saying(OTHER_CHAPTERS_DOWN),
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'S',
        workbench: Workbench::Lab,
        row: Row::Chapter,
        name: "lab-show",
        flags: &[],
        hint: "show",
        ask: Ask::No,
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'D',
        workbench: Workbench::Lab,
        row: Row::Lab(&[Nodes::Project]),
        name: "project-deploy",
        flags: &[],
        hint: "deploy",
        ask: Ask::Saying("writes the files under containerlab/ first"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'D',
        workbench: Workbench::Lab,
        row: Row::Lab(&[Nodes::Topology]),
        name: "containerlab-deploy",
        flags: &[],
        hint: "deploy",
        ask: Ask::Yes,
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'X',
        workbench: Workbench::Lab,
        row: Row::Lab(WITH_NODES),
        name: "containerlab-destroy",
        flags: &[],
        hint: "destroy",
        ask: Ask::Saying("removes every node of the lab"),
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'R',
        workbench: Workbench::Lab,
        row: Row::Lab(&[Nodes::Project]),
        name: "project-render",
        flags: &[],
        hint: "render",
        ask: Ask::No,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'S',
        workbench: Workbench::Lab,
        row: Row::Lab(WITH_NODES),
        name: "containerlab-inspect",
        flags: &[],
        hint: "show",
        ask: Ask::No,
        sudo: true,
        hands_back: HandsBack::Nothing,
        login: false,
    },
    Action {
        key: 'P',
        workbench: Workbench::Devices,
        row: Row::Node,
        name: "push",
        flags: &[],
        hint: "push",
        ask: Ask::Push,
        sudo: false,
        hands_back: HandsBack::Folder,
        login: true,
    },
    Action {
        key: 'F',
        workbench: Workbench::Devices,
        row: Row::Interface,
        name: "flap",
        flags: &[],
        hint: "flap",
        ask: Ask::Flap,
        sudo: false,
        hands_back: HandsBack::Nothing,
        login: true,
    },
];

pub(crate) const ENVIRONMENT: &str = "needs an environment with a nobs.toml";
pub(crate) const SOURCE_DEVICE: &str = "needs a device listed in the source of truth";
pub(crate) const LAB_NODES: &str = "needs a lab with nodes that nobs reaches over SSH";
pub(crate) const INTENDED: &str = "needs intended config for this device from the source of truth";
pub(crate) const DRIVER: &str = "needs a device of a kind nobs has a driver for";
pub(crate) const LOOPBACK: &str = "flap is not offered on a loopback interface";
pub(crate) const CHAPTER: &str = "needs a chapter of a book lab";
pub(crate) const LAB_FOLDER: &str = "needs an environment folder that nobs found";
pub(crate) const SCENARIO: &str = "needs a scenario selected in the list";

pub(crate) fn need_text(action: &Action, target: Option<&Target>, model: &Model) -> &'static str {
    let environment = model
        .located()
        .is_some_and(|lab| matches!(lab.kind, Kind::Environment(_)));
    let lab = model.located().is_some() && fits(action, model);
    match action.row {
        Row::Stack => ENVIRONMENT,
        Row::Service => ENVIRONMENT,
        Row::Device if environment => SOURCE_DEVICE,
        Row::Device => ENVIRONMENT,
        Row::Node if lab && action.ask == Ask::Push && target.is_some() => INTENDED,
        Row::Interface if lab && target.is_some_and(|target| on_loopback(target, model)) => {
            LOOPBACK
        }
        Row::Interface if lab => DRIVER,
        Row::Node | Row::Interface | Row::EveryNode => LAB_NODES,
        Row::Chapter => CHAPTER,
        Row::Lab(_) => LAB_FOLDER,
    }
}

fn on_loopback(target: &Target, model: &Model) -> bool {
    matches!(target, Target::Interface { device, interface } if model.is_loopback(device, interface))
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
    command_words_on(action, action.words())
}

fn command_words_on(
    action: &Action,
    path: Vec<&'static str>,
) -> impl Iterator<Item = Vec<OsString>> {
    path.into_iter()
        .chain(action.writes().then_some(YES))
        .chain(action.sudo.then_some("--sudo-no-prompt"))
        .map(|word| vec![OsString::from(word)])
}

pub(crate) fn pair(flag: &str, value: impl Into<OsString>) -> Vec<OsString> {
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
                .filter(|stack| runs_service_actions(stack))?;
            let chapter = (stack.kind == StackKind::BookLab).then(|| pair("-s", &stack.name));
            let docker = chapter.as_ref().map(|_| vec![OsString::from("docker")]);
            let shell = (action.words() == EXEC).then(|| vec![OsString::from("sh")]);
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
        (Row::Interface, target) if on_loopback(target, model) => return None,
        (Row::Interface, Target::Interface { device, interface }) if simulated(model) => {
            let lab = model
                .located()
                .filter(|lab| matches!(lab.kind, Kind::Environment(_)))?;
            let args = command_words_on(action, FLAP_SIMULATED.to_vec())
                .chain([pair("-d", device), pair("-i", interface)])
                .collect();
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

pub(crate) fn verdict(action: &Action, model: &Model) -> Verdict {
    let environment = match action.row {
        Row::Stack | Row::Service => model
            .stacks()
            .get(model.selected_stack())
            .and_then(|stack| stack.environment.as_ref()),
        _ => model.environment(),
    };
    table::rule_over(environment, action.entry(), !simulated(model))
}

pub(crate) fn simulated(model: &Model) -> bool {
    model
        .environment()
        .is_some_and(|environment| environment.devices.reach == Reach::Simulated)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowed(());

pub(crate) fn allowed(action: &Action, model: &Model) -> Result<Allowed, String> {
    match verdict(action, model) {
        Verdict::Deny(text) => Err(text),
        Verdict::Run | Verdict::Ask => Ok(Allowed(())),
    }
}

#[cfg(test)]
pub(crate) fn granted() -> Allowed {
    use crate::shell::tests::{stack, start};
    allowed(&ACTIONS[0], &Model::new(start(vec![stack("a", &[])]))).unwrap()
}

pub(crate) fn menu_word(action: &Action, blocked: bool, model: &Model) -> &'static str {
    let screen_asks = matches!(action.ask, Ask::Always | Ask::Push | Ask::Text | Ask::Flap);
    match (verdict(action, model), blocked) {
        (Verdict::Deny(_), _) => "denied",
        (_, true) => "cannot run here",
        (Verdict::Ask, false) => "asks first",
        (Verdict::Run, false) if action.ask == Ask::Flap => "asks in a form",
        (Verdict::Run, false) if screen_asks => "asks first",
        (Verdict::Run, false) => "runs at once",
    }
}

pub(crate) fn question(action: &Action, target: &Target, model: &Model, detail: &str) -> String {
    let stack = |index: &usize| {
        model
            .stacks()
            .get(*index)
            .map_or("", |stack| stack.name.as_str())
    };
    let thing = match target {
        Target::Stack(index) | Target::Chapter(index) => stack(index).to_string(),
        Target::Service(name) | Target::Device(name) => name.clone(),
        Target::Interface { device, interface } => format!("{interface} on {device}"),
        Target::Lab => model
            .located()
            .and_then(|lab| lab.dir.file_name())
            .map_or_else(
                || "the lab".to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
    };
    let maintained = model
        .devices()
        .iter()
        .any(|device| target.device() == Some(device.name.as_str()) && device.maintenance);
    let lead = match action.name {
        "up" => format!("Start every service of {thing}"),
        "down" => format!("Stop every service of {thing}"),
        "destroy" => format!("Destroy every service of {thing}"),
        "reset" => format!("Reset {thing}"),
        "workshop-preflight" => format!("Run the workshop check on {thing}"),
        "status" => format!("Ask each service of {thing} if it is up"),
        "restart" => format!("Restart {thing}"),
        "exec" => format!("Open a shell in {thing}"),
        "logs" => format!("Follow the logs of {thing}"),
        "maintenance" if maintained => format!("Clear maintenance on {thing}"),
        "maintenance" => format!("Set maintenance on {thing}"),
        "fetch" => format!("Read the running configuration of {thing}"),
        "run" => format!("Run \"{detail}\" on {thing}"),
        "check" => "Compare every device with its intended configuration".to_string(),
        "push" => format!(
            "Push the intended configuration ({detail}) to {thing}, which changes its running configuration"
        ),
        "flap" => format!("Flap {thing}: {detail}"),
        "shell" => format!("Open a terminal on {thing}"),
        "lab-deploy" => format!("Deploy chapter {thing}"),
        "lab-destroy" => format!("Destroy chapter {thing}"),
        "lab-purge" => format!("Purge the book lab {thing}"),
        "lab-prepare" => format!("Prepare chapter {thing}"),
        "lab-update" => format!("Update chapter {thing}"),
        "lab-rebuild" => format!("Rebuild chapter {thing}"),
        "lab-show" => format!("List what runs in the book lab {thing}"),
        "project-deploy" => format!("Deploy the lab {thing}"),
        "containerlab-deploy" => format!("Deploy the containerlab topology of {thing}"),
        "containerlab-destroy" => format!("Destroy the containerlab topology of {thing}"),
        "project-render" => format!("Write the containerlab files of {thing}"),
        "containerlab-inspect" => format!("List the nodes of {thing}"),
        name => format!("Run {name} on {thing}"),
    };
    match action.ask {
        Ask::Saying(saying) => format!("{lead}, which {saying}?"),
        _ => format!("{lead}?"),
    }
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
    fn only_status_fetch_check_all_and_show_only_read() {
        let reads: Vec<Vec<&str>> = ACTIONS
            .iter()
            .chain([&crate::terminal::SHELL])
            .filter(|action| !action.writes())
            .map(Action::words)
            .collect();
        assert_eq!(
            reads,
            [
                &["status"][..],
                &["device", "fetch"],
                &["device", "check"],
                &["lab", "show"],
                &["containerlab", "inspect"],
            ]
        );
    }

    #[test]
    fn every_action_names_a_table_entry_and_its_words_are_one_of_its_command_paths() {
        let shell_actions = [&crate::terminal::SHELL, &crate::shell::FOLLOW];
        let all = ACTIONS
            .iter()
            .chain(shell_actions)
            .chain(&crate::shell::SONDA_ACTIONS);
        for action in all {
            let entry = table::action(action.name);
            let entry = entry.unwrap_or_else(|| panic!("{} is not in the table", action.name));
            let words = action.words();
            let path = &words[..words.len() - action.flags.len()];
            assert!(entry.commands.contains(&path), "{}: {words:?}", action.name);
        }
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
