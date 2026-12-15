use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::de::value::MapAccessDeserializer;
use serde::de::{self, MapAccess, Visitor};
use serde::Deserialize;
use toml::de::{DeTable, Deserializer, Error};
use toml::Spanned;

use crate::names::Names;

const METRICS: &str = "prometheus";
const LOGS: &str = "loki";
const ALERTS: &str = "alertmanager";

#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    pub name: String,
    pub title: String,
    pub sot: Sot,
    pub devices: Devices,
    pub observability: Observability,
    pub services: Services,
    pub actions: Actions,
    pub workshop: Option<Extras>,
    pub file: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sot {
    pub backend: Backend,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    Infrahub {
        load_from: Option<PathBuf>,
        schema: Option<PathBuf>,
    },
    File {
        path: PathBuf,
    },
    NoFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Devices {
    pub reach: Reach,
    pub reach_written: bool,
    pub topology: Option<PathBuf>,
    pub network: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Simulated,
    Ssh,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Observability {
    pub metrics: System,
    pub logs: System,
    pub alerts: System,
    pub names: Names,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct System {
    pub backend: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Services {
    pub host: Host,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Host {
    Compose {
        file: PathBuf,
        project: Option<String>,
    },
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actions {
    pub read: Allow,
    pub write: Allow,
    pub written: bool,
    pub block: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allow {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extras {
    pub evidence_query: String,
    pub silence_hints: Vec<String>,
    pub workflow_label: Option<String>,
    pub cascade_prefix: Option<String>,
}

impl Environment {
    pub fn cascade_prefix(&self) -> String {
        self.workshop
            .as_ref()
            .and_then(|extras| extras.cascade_prefix.clone())
            .unwrap_or_else(|| format!("{}-cascade-", self.name))
    }

    pub fn workflow_label(&self) -> String {
        self.workshop
            .as_ref()
            .and_then(|extras| extras.workflow_label.clone())
            .unwrap_or_else(|| format!("{}_quarantine_bgp", self.name))
    }

    pub fn trigger_source(&self) -> &'static str {
        match self.workshop {
            Some(_) => Extras::TRIGGER_SOURCE,
            None => "environment-trigger",
        }
    }
}

impl Extras {
    pub const TRIGGER_SOURCE: &'static str = "workshop-trigger";
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEnvironment {
    name: Option<String>,
    title: Option<String>,
    sot: Option<RawSot>,
    #[serde(default)]
    devices: RawDevices,
    #[serde(default)]
    observability: RawObservability,
    #[serde(default)]
    services: RawServices,
    actions: Option<RawActions>,
    workshop: Option<RawExtras>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSot {
    backend: Option<String>,
    version: Option<String>,
    load_from: Option<PathBuf>,
    schema: Option<PathBuf>,
    path: Option<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDevices {
    reach: Option<String>,
    topology: Option<PathBuf>,
    network: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawObservability {
    metrics: Option<NameOrTable>,
    logs: Option<NameOrTable>,
    alerts: Option<NameOrTable>,
    #[serde(default)]
    names: Names,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSystem {
    backend: Option<String>,
    version: Option<String>,
}

struct NameOrTable(RawSystem);

impl<'de> Deserialize<'de> for NameOrTable {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NameOrTableVisitor;
        impl<'de> Visitor<'de> for NameOrTableVisitor {
            type Value = RawSystem;
            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a back-end name or a table with backend and version")
            }
            fn visit_str<E: de::Error>(self, name: &str) -> Result<RawSystem, E> {
                Ok(RawSystem {
                    backend: Some(name.to_string()),
                    version: None,
                })
            }
            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<RawSystem, M::Error> {
                RawSystem::deserialize(MapAccessDeserializer::new(map))
            }
        }
        deserializer
            .deserialize_any(NameOrTableVisitor)
            .map(NameOrTable)
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawServices {
    host: Option<String>,
    file: Option<PathBuf>,
    project: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawActions {
    read: Option<String>,
    write: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExtras {
    evidence_query: Option<String>,
    silence_hints: Option<Vec<String>>,
    workflow_label: Option<String>,
    cascade_prefix: Option<String>,
}

pub fn read_environment(text: &str, folder: &str) -> Result<Environment, String> {
    let root = DeTable::parse(text).map_err(|error| at_line(text, &error))?;
    if root.get_ref().contains_key("kind") {
        return Err("kind: no longer used; nobs.toml now describes an environment".to_string());
    }
    let raw: RawEnvironment = deserialize(text, root)?;
    let name = raw.name.unwrap_or_else(|| folder.to_string());
    let services = services(raw.services)?;
    let devices = devices(raw.devices)?;
    let block = raw.actions.is_some();
    let actions = raw.actions.unwrap_or_default();
    let written = actions.write.is_some();
    Ok(Environment {
        title: raw.title.unwrap_or_else(|| name.clone()),
        name,
        sot: sot(raw.sot)?,
        observability: Observability {
            metrics: system("observability.metrics", raw.observability.metrics, METRICS)?,
            logs: system("observability.logs", raw.observability.logs, LOGS)?,
            alerts: system("observability.alerts", raw.observability.alerts, ALERTS)?,
            names: raw.observability.names,
        },
        actions: Actions {
            read: allow("actions.read", actions.read, Allow::Allow)?,
            write: allow(
                "actions.write",
                actions.write,
                write_default(&services.host, &devices),
            )?,
            written,
            block,
        },
        devices,
        services,
        workshop: raw.workshop.map(extras).transpose()?,
        file: None,
    })
}

pub fn derived_environment(folder: &str, backend: Backend) -> Environment {
    let host = compose(None, None);
    let devices = Devices {
        reach: Reach::Ssh,
        reach_written: false,
        topology: None,
        network: None,
    };
    Environment {
        name: folder.to_string(),
        title: folder.to_string(),
        sot: Sot {
            backend,
            version: None,
        },
        observability: Observability {
            metrics: only(METRICS),
            logs: only(LOGS),
            alerts: only(ALERTS),
            names: Names::default(),
        },
        actions: Actions {
            read: Allow::Allow,
            write: write_default(&host, &devices),
            written: false,
            block: false,
        },
        devices,
        services: Services { host },
        workshop: None,
        file: None,
    }
}

fn write_default(host: &Host, devices: &Devices) -> Allow {
    let ssh = devices.reach_written && devices.reach == Reach::Ssh;
    if *host == Host::External || ssh {
        Allow::Deny
    } else {
        Allow::Allow
    }
}

fn compose(file: Option<PathBuf>, project: Option<String>) -> Host {
    Host::Compose {
        file: file.unwrap_or_else(|| PathBuf::from("docker-compose.yml")),
        project,
    }
}

fn only(backend: &str) -> System {
    System {
        backend: backend.to_string(),
        version: None,
    }
}

pub fn read_environment_file(path: &Path) -> Result<Environment, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    read_environment(&text, &folder_of(path))
        .map(|environment| Environment {
            file: Some(path.to_path_buf()),
            ..environment
        })
        .map_err(|error| format!("{}: {error}", path.display()))
}

pub(crate) fn folder_of(file: &Path) -> String {
    std::path::absolute(file)
        .ok()
        .and_then(|path| Some(path.parent()?.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

fn deserialize<'i, T: Deserialize<'i>>(
    text: &str,
    root: Spanned<DeTable<'i>>,
) -> Result<T, String> {
    T::deserialize(Deserializer::from(root.clone())).map_err(|error| {
        let message = error.message();
        if let Some(key) = quoted(message, "missing field `") {
            return format!("{key}: missing");
        }
        if let Some(key) = quoted(message, "unknown field `") {
            let path = error
                .span()
                .and_then(|span| key_at(root.get_ref(), span.start))
                .unwrap_or_else(|| key.to_string());
            return format!("{path}: unknown key");
        }
        match error
            .span()
            .and_then(|span| key_at(root.get_ref(), span.start))
        {
            Some(key) => format!("{key}: {message}"),
            None => at_line(text, &error),
        }
    })
}

fn quoted<'m>(message: &'m str, prefix: &str) -> Option<&'m str> {
    message.strip_prefix(prefix)?.split('`').next()
}

fn key_at(table: &DeTable, offset: usize) -> Option<String> {
    table.iter().find_map(|(key, value)| {
        if let Some(inner) = value
            .get_ref()
            .as_table()
            .and_then(|table| key_at(table, offset))
        {
            return Some(format!("{}.{inner}", key.get_ref()));
        }
        (key.span().contains(&offset) || value.span().contains(&offset))
            .then(|| key.get_ref().to_string())
    })
}

fn at_line(text: &str, error: &Error) -> String {
    match error.span() {
        Some(span) => {
            let before = &text.as_bytes()[..span.start.min(text.len())];
            let line = before.iter().filter(|byte| **byte == b'\n').count() + 1;
            format!("line {line}: {}", error.message())
        }
        None => error.message().to_string(),
    }
}

fn must_be(key: &str, allowed: &[&str], value: &str) -> String {
    let quoted: Vec<String> = allowed.iter().map(|one| format!("\"{one}\"")).collect();
    let list = match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    };
    format!("{key}: must be {list}, not \"{value}\"")
}

fn sot(raw: Option<RawSot>) -> Result<Sot, String> {
    let raw = raw.ok_or("sot: missing")?;
    let backend = match raw.backend.as_deref() {
        None => return Err("sot.backend: missing".to_string()),
        Some("infrahub") => {
            if raw.path.is_some() {
                return Err("sot.path: only for backend \"file\"".to_string());
            }
            Backend::Infrahub {
                load_from: raw.load_from,
                schema: raw.schema,
            }
        }
        Some("file") => {
            if raw.load_from.is_some() {
                return Err("sot.load_from: only for backend \"infrahub\"".to_string());
            }
            if raw.schema.is_some() {
                return Err("sot.schema: only for backend \"infrahub\"".to_string());
            }
            Backend::File {
                path: raw
                    .path
                    .ok_or("sot.path: needed when backend is \"file\"")?,
            }
        }
        Some(other) => return Err(must_be("sot.backend", &["infrahub", "file"], other)),
    };
    Ok(Sot {
        backend,
        version: raw.version,
    })
}

fn devices(raw: RawDevices) -> Result<Devices, String> {
    let reach = match raw.reach.as_deref() {
        None | Some("simulated") => Reach::Simulated,
        Some("ssh") => Reach::Ssh,
        Some(other) => return Err(must_be("devices.reach", &["simulated", "ssh"], other)),
    };
    Ok(Devices {
        reach,
        reach_written: raw.reach.is_some(),
        topology: raw.topology,
        network: raw.network,
    })
}

fn system(key: &str, raw: Option<NameOrTable>, allowed: &str) -> Result<System, String> {
    let Some(NameOrTable(RawSystem { backend, version })) = raw else {
        return Ok(only(allowed));
    };
    match backend.as_deref() {
        Some(name) if name == allowed => Ok(System {
            backend: name.to_string(),
            version,
        }),
        Some(other) => Err(must_be(key, &[allowed], other)),
        None => Err(format!("{key}.backend: missing")),
    }
}

fn services(raw: RawServices) -> Result<Services, String> {
    let host = match raw.host.as_deref() {
        None | Some("compose") => compose(raw.file, raw.project),
        Some("external") => {
            if raw.file.is_some() {
                return Err("services.file: only for host \"compose\"".to_string());
            }
            if raw.project.is_some() {
                return Err("services.project: only for host \"compose\"".to_string());
            }
            Host::External
        }
        Some(other) => return Err(must_be("services.host", &["compose", "external"], other)),
    };
    Ok(Services { host })
}

fn allow(key: &str, value: Option<String>, default: Allow) -> Result<Allow, String> {
    match value.as_deref() {
        None => Ok(default),
        Some("allow") => Ok(Allow::Allow),
        Some("ask") => Ok(Allow::Ask),
        Some("deny") => Ok(Allow::Deny),
        Some(other) => Err(must_be(key, &["allow", "ask", "deny"], other)),
    }
}

fn extras(raw: RawExtras) -> Result<Extras, String> {
    Ok(Extras {
        evidence_query: raw
            .evidence_query
            .ok_or("workshop.evidence_query: missing")?,
        silence_hints: raw.silence_hints.ok_or("workshop.silence_hints: missing")?,
        workflow_label: raw.workflow_label,
        cascade_prefix: raw.cascade_prefix,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::Bgp;

    const FULL: &str = r#"name = "packt"
title = "Packt"
[sot]
backend = "infrahub"
version = "1.11"
load_from = "lab_vars.yml"
schema = "infrahub/schema.yml"
[devices]
reach = "simulated"
topology = "containerlab/lab.clab.yml"
network = "netobs"
[observability]
metrics = "prometheus"
logs = "loki"
alerts = "alertmanager"
[services]
host = "compose"
file = "docker-compose.yml"
project = "packt"
[actions]
read = "allow"
write = "ask"
[workshop]
workflow_label = "packt_quarantine_bgp"
cascade_prefix = "packt-cascade-"
evidence_query = '{device="{device}"}'
silence_hints = ["Workshop"]
"#;

    const SMALL: &str = "[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n";

    const EXTRAS: &str = "[workshop]\nevidence_query = \"q\"\nsilence_hints = [\"Workshop\"]\n";

    fn environment(text: &str) -> Environment {
        read_environment(text, "lab").unwrap()
    }

    fn error(text: &str) -> String {
        read_environment(text, "lab").unwrap_err()
    }

    fn system(backend: &str) -> System {
        System {
            backend: backend.to_string(),
            version: None,
        }
    }

    #[test]
    fn the_full_example_parses_to_every_block() {
        assert_eq!(
            environment(FULL),
            Environment {
                name: "packt".to_string(),
                title: "Packt".to_string(),
                sot: Sot {
                    backend: Backend::Infrahub {
                        load_from: Some(PathBuf::from("lab_vars.yml")),
                        schema: Some(PathBuf::from("infrahub/schema.yml")),
                    },
                    version: Some("1.11".to_string()),
                },
                devices: Devices {
                    reach: Reach::Simulated,
                    reach_written: true,
                    topology: Some(PathBuf::from("containerlab/lab.clab.yml")),
                    network: Some("netobs".to_string()),
                },
                observability: Observability {
                    metrics: system("prometheus"),
                    logs: system("loki"),
                    alerts: system("alertmanager"),
                    names: Names::default(),
                },
                services: Services {
                    host: Host::Compose {
                        file: PathBuf::from("docker-compose.yml"),
                        project: Some("packt".to_string()),
                    },
                },
                actions: Actions {
                    read: Allow::Allow,
                    write: Allow::Ask,
                    written: true,
                    block: true,
                },
                workshop: Some(Extras {
                    evidence_query: "{device=\"{device}\"}".to_string(),
                    silence_hints: vec!["Workshop".to_string()],
                    workflow_label: Some("packt_quarantine_bgp".to_string()),
                    cascade_prefix: Some("packt-cascade-".to_string()),
                }),
                file: None,
            }
        );
    }

    #[test]
    fn the_smallest_file_gets_every_default() {
        assert_eq!(
            environment(SMALL),
            Environment {
                name: "lab".to_string(),
                title: "lab".to_string(),
                sot: Sot {
                    backend: Backend::File {
                        path: PathBuf::from("devices.yml"),
                    },
                    version: None,
                },
                devices: Devices {
                    reach: Reach::Simulated,
                    reach_written: false,
                    topology: None,
                    network: None,
                },
                observability: Observability {
                    metrics: system("prometheus"),
                    logs: system("loki"),
                    alerts: system("alertmanager"),
                    names: Names::default(),
                },
                services: Services {
                    host: Host::Compose {
                        file: PathBuf::from("docker-compose.yml"),
                        project: None,
                    },
                },
                actions: Actions {
                    read: Allow::Allow,
                    write: Allow::Allow,
                    written: false,
                    block: false,
                },
                workshop: None,
                file: None,
            }
        );
    }

    #[test]
    fn the_title_defaults_to_the_given_name() {
        assert_eq!(environment(&format!("name = \"x\"\n{SMALL}")).title, "x");
    }

    #[test]
    fn kind_is_refused() {
        assert_eq!(
            error(&format!("kind = \"lab\"\n{SMALL}")),
            "kind: no longer used; nobs.toml now describes an environment"
        );
    }

    #[test]
    fn an_unknown_key_names_its_full_dotted_path() {
        assert_eq!(
            error(&format!("colour = \"red\"\n{SMALL}")),
            "colour: unknown key"
        );
        assert_eq!(
            error(&format!("{SMALL}[devices]\ncolour = \"red\"\n")),
            "devices.colour: unknown key"
        );
        assert_eq!(
            error(&format!(
                "{SMALL}[observability]\nmetrics = {{ backend = \"prometheus\", colour = \"red\" }}\n"
            )),
            "observability.metrics.colour: unknown key"
        );
    }

    #[test]
    fn a_missing_sot_or_backend_is_an_error() {
        assert_eq!(error("name = \"x\"\n"), "sot: missing");
        assert_eq!(
            error("[sot]\npath = \"devices.yml\"\n"),
            "sot.backend: missing"
        );
    }

    #[test]
    fn another_backend_is_an_error() {
        assert_eq!(
            error("[sot]\nbackend = \"netbox\"\n"),
            "sot.backend: must be \"infrahub\" or \"file\", not \"netbox\""
        );
    }

    #[test]
    fn the_keys_of_each_backend_are_checked() {
        assert_eq!(
            error("[sot]\nbackend = \"file\"\n"),
            "sot.path: needed when backend is \"file\""
        );
        assert_eq!(
            error("[sot]\nbackend = \"infrahub\"\npath = \"devices.yml\"\n"),
            "sot.path: only for backend \"file\""
        );
        assert_eq!(
            error(&format!("{SMALL}load_from = \"lab_vars.yml\"\n")),
            "sot.load_from: only for backend \"infrahub\""
        );
        assert_eq!(
            error(&format!("{SMALL}schema = \"schema.yml\"\n")),
            "sot.schema: only for backend \"infrahub\""
        );
    }

    #[test]
    fn reach_reads_ssh_and_refuses_another_value() {
        assert_eq!(
            environment(&format!("{SMALL}[devices]\nreach = \"ssh\"\n"))
                .devices
                .reach,
            Reach::Ssh
        );
        assert_eq!(
            error(&format!("{SMALL}[devices]\nreach = \"x\"\n")),
            "devices.reach: must be \"simulated\" or \"ssh\", not \"x\""
        );
    }

    #[test]
    fn each_observability_key_has_only_one_value() {
        for (key, only) in [
            ("metrics", "prometheus"),
            ("logs", "loki"),
            ("alerts", "alertmanager"),
        ] {
            assert_eq!(
                error(&format!("{SMALL}[observability]\n{key} = \"x\"\n")),
                format!("observability.{key}: must be \"{only}\", not \"x\"")
            );
        }
    }

    #[test]
    fn metrics_reads_as_a_name_and_as_a_table_with_a_version() {
        assert_eq!(
            environment(&format!(
                "{SMALL}[observability]\nmetrics = \"prometheus\"\n"
            ))
            .observability
            .metrics,
            system("prometheus")
        );
        assert_eq!(
            environment(&format!(
                "{SMALL}[observability]\nmetrics = {{ backend = \"prometheus\", version = \"3\" }}\n"
            ))
            .observability
            .metrics,
            System {
                backend: "prometheus".to_string(),
                version: Some("3".to_string()),
            }
        );
        assert_eq!(
            error(&format!(
                "{SMALL}[observability]\nmetrics = {{ version = \"3\" }}\n"
            )),
            "observability.metrics.backend: missing"
        );
    }

    #[test]
    fn names_override_a_few_keys_and_keep_the_other_defaults() {
        let names = environment(&format!(
            "{SMALL}[observability.names]\ndevice = \"host\"\ntraffic_in = \"if_in_bytes\"\n[observability.names.bgp]\nmetric = \"bgp_state\"\ngood = 6\n"
        ))
        .observability
        .names;

        assert_eq!(
            names,
            Names {
                device: "host".to_string(),
                traffic_in: "if_in_bytes".to_string(),
                bgp: Bgp {
                    metric: "bgp_state".to_string(),
                    good: 6.0,
                    ..Bgp::default()
                },
                ..Names::default()
            }
        );
    }

    #[test]
    fn an_unknown_names_key_is_an_error() {
        assert_eq!(
            error(&format!("{SMALL}[observability.names]\ncolour = \"red\"\n")),
            "observability.names.colour: unknown key"
        );
        assert_eq!(
            error(&format!(
                "{SMALL}[observability.names.bgp]\ncolour = \"red\"\n"
            )),
            "observability.names.bgp.colour: unknown key"
        );
    }

    #[test]
    fn a_derived_environment_has_the_default_names() {
        assert_eq!(
            derived_environment("lab", Backend::NoFile)
                .observability
                .names,
            Names::default()
        );
    }

    #[test]
    fn another_host_is_an_error() {
        assert_eq!(
            error(&format!("{SMALL}[services]\nhost = \"kubernetes\"\n")),
            "services.host: must be \"compose\" or \"external\", not \"kubernetes\""
        );
    }

    #[test]
    fn file_and_project_are_only_for_compose() {
        assert_eq!(
            error(&format!(
                "{SMALL}[services]\nhost = \"external\"\nfile = \"c.yml\"\n"
            )),
            "services.file: only for host \"compose\""
        );
        assert_eq!(
            error(&format!(
                "{SMALL}[services]\nhost = \"external\"\nproject = \"p\"\n"
            )),
            "services.project: only for host \"compose\""
        );
    }

    #[test]
    fn another_action_value_is_an_error() {
        for key in ["read", "write"] {
            assert_eq!(
                error(&format!("{SMALL}[actions]\n{key} = \"x\"\n")),
                format!("actions.{key}: must be \"allow\", \"ask\" or \"deny\", not \"x\"")
            );
        }
    }

    #[test]
    fn write_defaults_to_deny_for_external_and_allow_for_compose_and_an_explicit_value_wins() {
        let external = format!("{SMALL}[services]\nhost = \"external\"\n");
        assert_eq!(environment(&external).services.host, Host::External);
        assert_eq!(environment(&external).actions.write, Allow::Deny);
        assert_eq!(
            environment(&format!("{SMALL}[services]\nhost = \"compose\"\n"))
                .actions
                .write,
            Allow::Allow
        );
        assert_eq!(
            environment(&format!("{external}[actions]\nwrite = \"allow\"\n")).actions,
            Actions {
                read: Allow::Allow,
                write: Allow::Allow,
                written: true,
                block: true,
            }
        );
        assert_eq!(
            environment(&format!(
                "{SMALL}[actions]\nread = \"ask\"\nwrite = \"deny\"\n"
            ))
            .actions,
            Actions {
                read: Allow::Ask,
                write: Allow::Deny,
                written: true,
                block: true,
            }
        );
    }

    #[test]
    fn the_workshop_block_needs_evidence_query_and_silence_hints() {
        assert_eq!(
            error(&format!("{SMALL}[workshop]\nsilence_hints = []\n")),
            "workshop.evidence_query: missing"
        );
        assert_eq!(
            error(&format!("{SMALL}[workshop]\nevidence_query = \"q\"\n")),
            "workshop.silence_hints: missing"
        );
    }

    #[test]
    fn cascade_prefix_and_workflow_label_come_from_the_block_or_the_name() {
        let without = environment(SMALL);
        assert_eq!(without.cascade_prefix(), "lab-cascade-");
        assert_eq!(without.workflow_label(), "lab_quarantine_bgp");
        let block_without_them = environment(&format!("{SMALL}{EXTRAS}"));
        assert_eq!(block_without_them.cascade_prefix(), "lab-cascade-");
        assert_eq!(block_without_them.workflow_label(), "lab_quarantine_bgp");
        let with = environment(FULL);
        assert_eq!(with.cascade_prefix(), "packt-cascade-");
        assert_eq!(with.workflow_label(), "packt_quarantine_bgp");
    }

    #[test]
    fn the_trigger_source_is_the_workshop_one_only_with_the_block() {
        assert_eq!(environment(SMALL).trigger_source(), "environment-trigger");
        assert_eq!(
            environment(&format!("{SMALL}{EXTRAS}")).trigger_source(),
            "workshop-trigger"
        );
    }

    #[test]
    fn a_wrong_type_names_the_dotted_key_on_one_line() {
        assert_eq!(
            error(&format!("{SMALL}[devices]\nnetwork = 1\n")),
            "devices.network: invalid type: integer `1`, expected a string"
        );
    }

    #[test]
    fn silence_hints_that_is_not_a_list_is_an_error() {
        let error = error(&format!(
            "{SMALL}[workshop]\nevidence_query = \"q\"\nsilence_hints = \"x\"\n"
        ));
        assert!(error.starts_with("workshop.silence_hints: "), "{error}");
    }

    #[test]
    fn a_syntax_error_names_the_line_on_one_line() {
        let error = error("[sot]\nbackend = \n");
        assert!(error.starts_with("line 2: "), "{error}");
        assert!(!error.contains('\n'), "{error}");
    }

    #[test]
    fn read_environment_file_names_the_path_and_takes_the_folder_name() {
        let dir = std::env::temp_dir().join(format!("nobs-environment-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("nobs.toml");
        fs::write(&path, SMALL).unwrap();
        let good = read_environment_file(&path);
        fs::write(&path, "name = \"x\"\n").unwrap();
        let bad = read_environment_file(&path);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            good.unwrap().name,
            dir.file_name().unwrap().to_string_lossy()
        );
        assert_eq!(bad, Err(format!("{}: sot: missing", path.display())));
    }
}
