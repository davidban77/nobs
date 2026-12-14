use crate::environment::{Allow, Backend, Environment, Host, Reach};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    Write,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    Environment,
    Service,
    Device,
    Interface,
    Alert,
    Chapter,
    Lab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Simulated,
    Ssh,
    Api(&'static str),
    Docker,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Topology,
    Simulator,
    SourceOfTruth,
    Compose,
}

#[derive(Debug)]
pub struct Action {
    pub name: &'static str,
    pub about: &'static str,
    pub kind: Kind,
    pub on: On,
    pub needs: &'static [Need],
    pub ways: &'static [Way],
    pub commands: &'static [&'static [&'static str]],
    pub confirm: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Run,
    Ask,
    Deny(String),
}

const fn entry(
    name: &'static str,
    about: &'static str,
    kind: Kind,
    on: On,
    needs: &'static [Need],
    ways: &'static [Way],
    commands: &'static [&'static [&'static str]],
) -> Action {
    Action {
        name,
        about,
        kind,
        on,
        needs,
        ways,
        commands,
        confirm: false,
    }
}

const fn asking(
    name: &'static str,
    about: &'static str,
    kind: Kind,
    on: On,
    needs: &'static [Need],
    ways: &'static [Way],
    commands: &'static [&'static [&'static str]],
) -> Action {
    Action {
        confirm: true,
        ..entry(name, about, kind, on, needs, ways, commands)
    }
}

use Kind::{Read, Write};

const COMPOSE: &[Need] = &[Need::Compose];
const TOPOLOGY: &[Need] = &[Need::Topology];
const SIMULATOR: &[Need] = &[Need::Simulator];
const SOT: &[Need] = &[Need::SourceOfTruth];
const DOCKER: &[Way] = &[Way::Docker];
const LOCAL: &[Way] = &[Way::Local];
const SSH: &[Way] = &[Way::Ssh];
const SONDA: &[Way] = &[Way::Api("sonda")];
const INFRAHUB: &[Way] = &[Way::Api("sot")];
const SERVICES: &[Way] = &[Way::Api("all")];

pub const ACTIONS: &[Action] = &[
    entry(
        "up",
        "start the environment",
        Write,
        On::Environment,
        COMPOSE,
        DOCKER,
        &[&["up"]],
    ),
    entry(
        "down",
        "stop the environment, keep the volumes",
        Write,
        On::Environment,
        COMPOSE,
        DOCKER,
        &[&["down"]],
    ),
    asking(
        "destroy",
        "stop the environment and remove its volumes",
        Write,
        On::Environment,
        COMPOSE,
        DOCKER,
        &[&["destroy"], &["docker", "destroy"]],
    ),
    entry(
        "build",
        "build the images and start the services",
        Write,
        On::Environment,
        COMPOSE,
        DOCKER,
        &[&["build"], &["docker", "build"]],
    ),
    entry(
        "status",
        "ask each service if it is up",
        Read,
        On::Environment,
        &[],
        SERVICES,
        &[&["status"]],
    ),
    asking(
        "reset",
        "bring the workshop back to its starting state",
        Write,
        On::Environment,
        COMPOSE,
        &[Way::Api("all"), Way::Docker],
        &[&["workshop", "reset"]],
    ),
    asking(
        "workshop-preflight",
        "run the workshop end to end once",
        Write,
        On::Environment,
        COMPOSE,
        &[Way::Simulated, Way::Api("all")],
        &[&["workshop", "preflight"]],
    ),
    entry(
        "setup",
        "check this machine and write the .env file",
        Write,
        On::Environment,
        &[],
        LOCAL,
        &[&["setup"]],
    ),
    asking(
        "restart",
        "restart a service",
        Write,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["restart"], &["docker", "restart"]],
    ),
    entry(
        "start",
        "start a service",
        Write,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["docker", "start"]],
    ),
    entry(
        "stop",
        "stop a service",
        Write,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["docker", "stop"]],
    ),
    entry(
        "pull",
        "pull the images",
        Write,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["docker", "pull"]],
    ),
    entry(
        "remove",
        "remove stopped containers",
        Write,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["docker", "rm"]],
    ),
    entry(
        "update",
        "pull and recreate a service",
        Write,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["docker", "update"]],
    ),
    entry(
        "debug",
        "start a service in the foreground",
        Write,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["docker", "debug"]],
    ),
    entry(
        "network",
        "create the shared network",
        Write,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["docker", "network"]],
    ),
    entry(
        "exec",
        "run a command inside a service",
        Write,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["exec"], &["docker", "exec"]],
    ),
    entry(
        "logs",
        "show the logs of a service",
        Read,
        On::Service,
        COMPOSE,
        DOCKER,
        &[&["logs"], &["docker", "logs"]],
    ),
    entry(
        "scenarios",
        "list the scenarios of the simulator",
        Read,
        On::Environment,
        SIMULATOR,
        SONDA,
        &[&["scenarios"], &["sonda", "list"]],
    ),
    asking(
        "maintenance",
        "set or clear the maintenance flag of a device",
        Write,
        On::Device,
        SOT,
        INFRAHUB,
        &[&["maintenance"]],
    ),
    entry(
        "fetch",
        "read the running configuration of a device",
        Read,
        On::Device,
        TOPOLOGY,
        SSH,
        &[&["device", "fetch"]],
    ),
    entry(
        "run",
        "run a command on a device",
        Write,
        On::Device,
        TOPOLOGY,
        SSH,
        &[&["device", "run"]],
    ),
    entry(
        "check",
        "compare every device with its intended configuration",
        Read,
        On::Device,
        TOPOLOGY,
        SSH,
        &[&["device", "check"]],
    ),
    asking(
        "push",
        "push the intended configuration to a device",
        Write,
        On::Device,
        TOPOLOGY,
        SSH,
        &[&["device", "push"]],
    ),
    entry(
        "shell",
        "open a shell on a device",
        Write,
        On::Device,
        TOPOLOGY,
        SSH,
        &[&["device", "shell"]],
    ),
    asking(
        "flap",
        "take an interface down and up again",
        Write,
        On::Interface,
        &[],
        &[Way::Simulated, Way::Ssh],
        &[&["device", "flap"], &["flap-interface"]],
    ),
    entry(
        "incident",
        "start a link-failover incident",
        Write,
        On::Interface,
        SIMULATOR,
        &[Way::Simulated],
        &[&["incident"]],
    ),
    entry(
        "silences",
        "list the silences of the alerts service",
        Read,
        On::Alert,
        &[],
        &[Way::Api("alerts")],
        &[&["silences"]],
    ),
    entry(
        "scenario-load",
        "start a scenario in the simulator",
        Write,
        On::Environment,
        SIMULATOR,
        SONDA,
        &[&["sonda", "load"]],
    ),
    entry(
        "scenario-delete",
        "stop a scenario in the simulator",
        Write,
        On::Environment,
        SIMULATOR,
        SONDA,
        &[&["sonda", "delete"]],
    ),
    entry(
        "event",
        "send an event to the simulator",
        Write,
        On::Environment,
        SIMULATOR,
        SONDA,
        &[&["sonda", "event"]],
    ),
    entry(
        "sot-load",
        "load the data into the source of truth",
        Write,
        On::Environment,
        SOT,
        INFRAHUB,
        &[&["sot", "load"]],
    ),
    entry(
        "sot-schema",
        "apply a schema to the source of truth",
        Write,
        On::Environment,
        SOT,
        INFRAHUB,
        &[&["sot", "schema"]],
    ),
    entry(
        "nautobot-load",
        "load the lab into Nautobot",
        Write,
        On::Environment,
        &[],
        &[Way::Api("nautobot")],
        &[&["utils", "load-nautobot"]],
    ),
    entry(
        "nautobot-delete",
        "delete the lab from Nautobot",
        Write,
        On::Environment,
        &[],
        &[Way::Api("nautobot")],
        &[&["utils", "delete-nautobot"]],
    ),
    entry(
        "try-it",
        "run one step of the workshop",
        Write,
        On::Environment,
        COMPOSE,
        SERVICES,
        &[&["workshop", "try-it"]],
    ),
    entry(
        "cycle",
        "run the workshop cycle",
        Write,
        On::Environment,
        COMPOSE,
        SERVICES,
        &[&["workshop", "cycle"]],
    ),
    asking(
        "lab-deploy",
        "deploy a chapter of the book lab",
        Write,
        On::Chapter,
        &[],
        LOCAL,
        &[&["lab", "deploy"]],
    ),
    asking(
        "lab-destroy",
        "destroy a chapter of the book lab",
        Write,
        On::Chapter,
        &[],
        LOCAL,
        &[&["lab", "destroy"]],
    ),
    asking(
        "lab-purge",
        "take every scenario down and remove its volumes",
        Write,
        On::Chapter,
        &[],
        LOCAL,
        &[&["lab", "purge"]],
    ),
    asking(
        "lab-prepare",
        "prepare a chapter of the book lab",
        Write,
        On::Chapter,
        &[],
        LOCAL,
        &[&["lab", "prepare"]],
    ),
    asking(
        "lab-update",
        "recreate the services of a chapter",
        Write,
        On::Chapter,
        &[],
        LOCAL,
        &[&["lab", "update"]],
    ),
    asking(
        "lab-rebuild",
        "rebuild the services of a chapter",
        Write,
        On::Chapter,
        &[],
        LOCAL,
        &[&["lab", "rebuild"]],
    ),
    entry(
        "lab-show",
        "list what runs in the book lab",
        Read,
        On::Chapter,
        &[],
        LOCAL,
        &[&["lab", "show"]],
    ),
    asking(
        "project-deploy",
        "write the containerlab files and deploy them",
        Write,
        On::Lab,
        &[],
        LOCAL,
        &[&["project", "deploy"]],
    ),
    entry(
        "project-render",
        "write the containerlab files",
        Write,
        On::Lab,
        &[],
        LOCAL,
        &[&["project", "render"]],
    ),
    asking(
        "containerlab-deploy",
        "deploy the containerlab topology",
        Write,
        On::Lab,
        &[],
        LOCAL,
        &[&["containerlab", "deploy"]],
    ),
    asking(
        "containerlab-destroy",
        "destroy the containerlab topology",
        Write,
        On::Lab,
        &[],
        LOCAL,
        &[&["containerlab", "destroy"]],
    ),
    entry(
        "containerlab-inspect",
        "list the nodes of the topology",
        Read,
        On::Lab,
        &[],
        LOCAL,
        &[&["containerlab", "inspect"]],
    ),
];

pub fn action(name: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|action| action.name == name)
}

pub fn missing(environment: Option<&Environment>, action: &Action) -> Option<&'static str> {
    action
        .needs
        .iter()
        .find(|need| !environment.is_some_and(|environment| has(environment, **need)))
        .map(|need| match need {
            Need::Topology => "needs a topology",
            Need::Simulator => "needs a simulator",
            Need::SourceOfTruth => "needs a source of truth that can write",
            Need::Compose => "needs an environment with a Docker Compose file",
        })
}

fn has(environment: &Environment, need: Need) -> bool {
    match need {
        Need::Topology => environment.devices.topology.is_some(),
        Need::Simulator => environment.devices.reach == Reach::Simulated,
        Need::SourceOfTruth => matches!(environment.sot.backend, Backend::Infrahub { .. }),
        Need::Compose => matches!(environment.services.host, Host::Compose { .. }),
    }
}

pub fn rule(environment: Option<&Environment>, action: &Action) -> Verdict {
    match rule_before_confirm(environment, action) {
        Verdict::Run if action.confirm => Verdict::Ask,
        verdict => verdict,
    }
}

pub fn rule_over(environment: Option<&Environment>, action: &Action, over_ssh: bool) -> Verdict {
    if action.name == "flap" && !over_ssh {
        rule_before_confirm(environment, action)
    } else {
        rule(environment, action)
    }
}

pub fn rule_before_confirm(environment: Option<&Environment>, action: &Action) -> Verdict {
    let Some(environment) = environment else {
        return Verdict::Run;
    };
    let actions = environment.actions;
    let (allow, line) = match action.kind {
        Read => (actions.read, "[actions] read = \"deny\""),
        Write if actions.written => (actions.write, "[actions] write = \"deny\""),
        Write if actions.block && environment.services.host == Host::External => (
            actions.write,
            "[services] host = \"external\" and no write key under [actions]",
        ),
        Write if environment.services.host == Host::External => (
            actions.write,
            "[services] host = \"external\" and no [actions] block",
        ),
        Write if actions.block => (
            actions.write,
            "[devices] reach = \"ssh\" and no write key under [actions]",
        ),
        Write => (
            actions.write,
            "[devices] reach = \"ssh\" and no [actions] block",
        ),
    };
    match allow {
        Allow::Allow => Verdict::Run,
        Allow::Ask => Verdict::Ask,
        Allow::Deny => Verdict::Deny(match &environment.file {
            Some(file) => format!("denied by nobs.toml: {line} ({})", file.display()),
            None => format!("denied by nobs.toml: {line}"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::environment::{derived_environment, read_environment};

    const SMALL: &str = "[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n";

    fn at_file(settings: &str) -> Environment {
        Environment {
            file: Some(PathBuf::from("/lab/nobs.toml")),
            ..read_environment(&format!("{SMALL}{settings}"), "lab").unwrap()
        }
    }

    fn named(name: &str) -> &'static Action {
        action(name).unwrap()
    }

    fn denied(line: &str) -> Verdict {
        Verdict::Deny(format!("denied by nobs.toml: {line} (/lab/nobs.toml)"))
    }

    #[test]
    fn a_read_and_a_write_follow_allow_ask_and_deny_of_the_actions_block() {
        let cases = [
            ("read", "allow", "status", Verdict::Run),
            ("read", "ask", "status", Verdict::Ask),
            (
                "read",
                "deny",
                "status",
                denied("[actions] read = \"deny\""),
            ),
            ("write", "allow", "up", Verdict::Run),
            ("write", "allow", "push", Verdict::Ask),
            ("write", "ask", "up", Verdict::Ask),
            ("write", "deny", "up", denied("[actions] write = \"deny\"")),
        ];
        for (key, value, name, verdict) in cases {
            let environment = at_file(&format!("[actions]\n{key} = \"{value}\"\n"));
            assert_eq!(
                rule(Some(&environment), named(name)),
                verdict,
                "{key} {value}"
            );
        }
    }

    #[test]
    fn external_services_or_written_ssh_deny_writes_only_without_a_write_key() {
        let external = "[services]\nhost = \"external\"\n";
        let ssh = "[devices]\nreach = \"ssh\"\n";
        let external_line = "[services] host = \"external\" and no [actions] block";
        let ssh_line = "[devices] reach = \"ssh\" and no [actions] block";
        assert_eq!(
            rule(Some(&at_file(external)), named("up")),
            denied(external_line)
        );
        assert_eq!(rule(Some(&at_file(ssh)), named("push")), denied(ssh_line));
        let external_key = "[services] host = \"external\" and no write key under [actions]";
        let ssh_key = "[devices] reach = \"ssh\" and no write key under [actions]";
        for (settings, line) in [(external, external_key), (ssh, ssh_key)] {
            assert_eq!(rule(Some(&at_file(settings)), named("fetch")), Verdict::Run);
            let with_block = at_file(&format!("{settings}[actions]\nread = \"allow\"\n"));
            assert_eq!(rule(Some(&with_block), named("push")), denied(line));
            let with_write = at_file(&format!("{settings}[actions]\nwrite = \"ask\"\n"));
            assert_eq!(rule(Some(&with_write), named("push")), Verdict::Ask);
        }
        assert_eq!(rule(Some(&at_file("")), named("up")), Verdict::Run);
        let local_block = at_file("[actions]\nread = \"ask\"\n");
        assert_eq!(rule(Some(&local_block), named("up")), Verdict::Run);
    }

    #[test]
    fn on_this_machine_reads_and_writes_run_and_only_the_confirm_actions_ask() {
        let derived = derived_environment("lab", Backend::NoFile);
        let small = at_file("");
        for environment in [Some(&small), Some(&derived), None] {
            assert_eq!(rule(environment, named("fetch")), Verdict::Run);
            assert_eq!(rule(environment, named("up")), Verdict::Run);
            assert_eq!(rule(environment, named("push")), Verdict::Ask);
            assert_eq!(
                rule_before_confirm(environment, named("push")),
                Verdict::Run
            );
        }
    }

    #[test]
    fn flap_asks_first_only_over_ssh_and_other_actions_ask_either_way() {
        let small = at_file("");
        assert_eq!(rule_over(Some(&small), named("flap"), false), Verdict::Run);
        assert_eq!(rule_over(Some(&small), named("flap"), true), Verdict::Ask);
        assert_eq!(rule_over(Some(&small), named("push"), false), Verdict::Ask);
    }

    #[test]
    fn a_deny_without_a_known_file_names_no_path() {
        let settings = format!("{SMALL}[actions]\nwrite = \"deny\"\n");
        let environment = read_environment(&settings, "lab").unwrap();
        assert_eq!(
            rule(Some(&environment), named("up")),
            Verdict::Deny("denied by nobs.toml: [actions] write = \"deny\"".to_string())
        );
    }

    #[test]
    fn missing_names_the_first_need_the_environment_settings_do_not_meet() {
        let small = at_file("");
        let ssh = at_file(
            "[devices]\nreach = \"ssh\"\ntopology = \"t.clab.yml\"\n[services]\nhost = \"external\"\n",
        );
        let cases = [
            (Some(&small), "status", None),
            (Some(&small), "up", None),
            (Some(&small), "incident", None),
            (Some(&small), "fetch", Some("needs a topology")),
            (
                Some(&small),
                "maintenance",
                Some("needs a source of truth that can write"),
            ),
            (Some(&ssh), "fetch", None),
            (Some(&ssh), "incident", Some("needs a simulator")),
            (
                Some(&ssh),
                "up",
                Some("needs an environment with a Docker Compose file"),
            ),
            (
                None,
                "up",
                Some("needs an environment with a Docker Compose file"),
            ),
            (None, "status", None),
        ];
        for (environment, name, text) in cases {
            assert_eq!(missing(environment, named(name)), text, "{name}");
        }
    }

    #[test]
    fn every_action_has_a_unique_name_and_at_least_one_command() {
        for (index, entry) in ACTIONS.iter().enumerate() {
            assert!(!entry.commands.is_empty(), "{}", entry.name);
            let seen = ACTIONS[..index]
                .iter()
                .any(|other| other.name == entry.name);
            assert!(!seen, "{}", entry.name);
        }
    }
}
