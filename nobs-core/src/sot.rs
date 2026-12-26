use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::de::IgnoredAny;

use crate::environment::{Backend, Environment};
use crate::infrahub;
use crate::lab::{self, TopologyNode};
use crate::lab_vars::{self, LabVars};
use crate::project;
use crate::render::NodeVars;
use crate::status::{self, Service};

const BODY_CUT: usize = 200;

pub const NO_FILE: &str =
    "no source of truth file here; add containerlab/lab_vars.yml or a nobs.toml with a [sot] block";

pub trait SourceOfTruth: Send + Sync {
    fn devices(&self) -> Result<Vec<Device>, Error>;
    fn device(&self, name: &str) -> Result<Option<Device>, Error>;
    fn set_maintenance(&self, device: &str, state: bool) -> Result<Maintenance, Error>;
    fn node_vars(&self, name: &str) -> Result<Option<NodeVars>, Error>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub kind: Option<String>,
    pub site: Option<String>,
    pub role: Option<String>,
    pub asn: Option<i64>,
    pub maintenance: bool,
    pub interfaces: Vec<Interface>,
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub role: Option<String>,
    pub address: Option<String>,
    pub expected_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub peer: String,
    pub afi_safi: Option<String>,
    pub expected_state: Option<String>,
    pub remote_as: Option<i64>,
    pub expected_prefixes: Option<i64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maintenance {
    pub previous: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Reach {
        url: String,
        reason: String,
    },
    Status {
        status: u16,
        path: String,
        body: String,
    },
    Graphql(String),
    NotReady(Vec<String>),
    NotFound {
        kind: String,
        device: String,
    },
    MaintenanceInFile,
    NoTemplateData,
    File(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Reach { url, reason } => {
                write!(f, "cannot reach {}: {reason}", status::without_login(url))
            }
            Error::Status { status, path, body } => {
                let body: String = body.chars().take(BODY_CUT).collect();
                write!(f, "the source of truth answered {status} on {path}: {body}")
            }
            Error::Graphql(message)
                if message.starts_with("Cannot query field")
                    && message.contains("on type 'Query'") =>
            {
                write!(
                    f,
                    "the source of truth is empty: no schema is loaded yet; run nobs sot load"
                )
            }
            Error::Graphql(message) => write!(f, "the source of truth: {message}"),
            Error::NotReady(kinds) => write!(
                f,
                "the {} schema kinds nobs needs ({}) are not visible to the source of truth after 30 s",
                status::row(Service::Sot).tool,
                kinds.join(", ")
            ),
            Error::NotFound { kind, device } => {
                write!(f, "{kind} {device} not found in the source of truth.")
            }
            Error::MaintenanceInFile => write!(
                f,
                "this environment's source of truth is a file, which cannot hold the maintenance flag"
            ),
            Error::NoTemplateData => write!(f, "the source of truth gives no data for templates"),
            Error::File(text) => f.write_str(text),
        }
    }
}

pub struct Fixed {
    devices: Mutex<Vec<Device>>,
    vars: Option<Vec<(String, NodeVars)>>,
}

impl Fixed {
    pub fn from_lab_vars(vars: &LabVars) -> Fixed {
        Fixed {
            devices: Mutex::new(vars.devices.iter().map(device_from).collect()),
            vars: Some(
                vars.devices
                    .iter()
                    .map(|device| (device.name.clone(), device.vars.clone()))
                    .collect(),
            ),
        }
    }

    fn from_topology(nodes: &[TopologyNode]) -> Fixed {
        let devices = nodes
            .iter()
            .map(|node| Device {
                name: node.name.clone(),
                kind: Some(node.kind.clone()).filter(|kind| !kind.is_empty()),
                site: None,
                role: None,
                asn: None,
                maintenance: false,
                interfaces: Vec::new(),
                sessions: Vec::new(),
            })
            .collect();
        Fixed {
            devices: Mutex::new(devices),
            vars: None,
        }
    }
}

impl SourceOfTruth for Fixed {
    fn devices(&self) -> Result<Vec<Device>, Error> {
        Ok(self.devices.lock().unwrap().clone())
    }

    fn device(&self, name: &str) -> Result<Option<Device>, Error> {
        Ok(self
            .devices
            .lock()
            .unwrap()
            .iter()
            .find(|device| device.name == name)
            .cloned())
    }

    fn set_maintenance(&self, device: &str, state: bool) -> Result<Maintenance, Error> {
        let mut devices = self.devices.lock().unwrap();
        let found = devices
            .iter_mut()
            .find(|candidate| candidate.name == device)
            .ok_or_else(|| Error::NotFound {
                kind: "device".to_string(),
                device: device.to_string(),
            })?;
        Ok(Maintenance {
            previous: std::mem::replace(&mut found.maintenance, state),
        })
    }

    fn node_vars(&self, name: &str) -> Result<Option<NodeVars>, Error> {
        Ok(self
            .vars
            .as_ref()
            .ok_or(Error::NoTemplateData)?
            .iter()
            .find(|(device, _)| device == name)
            .map(|(_, vars)| vars.clone()))
    }
}

pub struct FileSource {
    path: PathBuf,
}

impl FileSource {
    pub fn new(path: &Path) -> FileSource {
        FileSource {
            path: path.to_path_buf(),
        }
    }

    fn fixed(&self) -> Result<Fixed, Error> {
        read_text(&self.path)
            .and_then(|text| fixed_from(&text).map_err(|error| at(&self.path, error)))
            .map_err(Error::File)
    }
}

const NOT_A_SOURCE: &str = "not a source of truth file; it needs a top-level nodes (lab_vars), vars (nobs_project.yml) or topology (containerlab) key";

fn fixed_from(text: &str) -> Result<Fixed, String> {
    let keys = serde_saphyr::from_str::<HashMap<String, IgnoredAny>>(text).ok();
    let has = |key: &str| keys.as_ref().is_some_and(|keys| keys.contains_key(key));
    if has("topology") {
        return lab::topology_nodes(text).map(|nodes| Fixed::from_topology(&nodes));
    }
    let vars = if has("vars") {
        lab_vars::read(&project::read(text)?.lab_vars_yaml()?)?
    } else if has("nodes") || keys.is_none() {
        lab_vars::read(text)?
    } else {
        return Err(NOT_A_SOURCE.to_string());
    };
    Ok(Fixed::from_lab_vars(&vars))
}

impl SourceOfTruth for FileSource {
    fn devices(&self) -> Result<Vec<Device>, Error> {
        self.fixed()?.devices()
    }

    fn device(&self, name: &str) -> Result<Option<Device>, Error> {
        self.fixed()?.device(name)
    }

    fn set_maintenance(&self, _device: &str, _state: bool) -> Result<Maintenance, Error> {
        Err(Error::MaintenanceInFile)
    }

    fn node_vars(&self, name: &str) -> Result<Option<NodeVars>, Error> {
        self.fixed()?.node_vars(name)
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| at(path, error))
}

fn at(path: &Path, error: impl fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

pub fn named(backend: &Backend) -> String {
    match backend {
        Backend::Infrahub { .. } => status::row(Service::Sot).tool.to_string(),
        Backend::File { path } => format!("file {}", path.display()),
        Backend::NoFile => "no file".to_string(),
    }
}

pub fn open(
    environment: &Environment,
    dir: &Path,
    address: Option<&str>,
    token: Option<&str>,
    kind: Option<&str>,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> (Option<String>, Result<Box<dyn SourceOfTruth>, String>) {
    match &environment.sot.backend {
        Backend::File { path } => return (None, Ok(Box::new(FileSource::new(&dir.join(path))))),
        Backend::NoFile => {
            let empty = LabVars {
                devices: Vec::new(),
            };
            return (None, Ok(Box::new(Fixed::from_lab_vars(&empty))));
        }
        Backend::Infrahub { .. } => {}
    }
    let (line, client) = infrahub::connect(address, token, lookup);
    let source = client.map(|mut client| {
        if let Some(kind) = kind {
            client.set_maintenance_kind(kind);
        }
        Box::new(client) as Box<dyn SourceOfTruth>
    });
    (line, source)
}

fn device_from(device: &lab_vars::Device) -> Device {
    Device {
        name: device.name.clone(),
        kind: device.kind.clone(),
        site: Some(device.site.clone()),
        role: Some(device.role.clone()),
        asn: device.asn,
        maintenance: device.maintenance,
        interfaces: device
            .interfaces
            .iter()
            .map(|interface| Interface {
                name: interface.name.clone(),
                role: Some(interface.role.clone()),
                address: interface.ip.clone(),
                expected_state: Some(interface.expected_state.clone()),
            })
            .collect(),
        sessions: device
            .sessions
            .iter()
            .map(|session| Session {
                peer: session.peer.clone(),
                afi_safi: Some(session.afi_safi.clone()),
                expected_state: Some(session.expected_state.clone()),
                remote_as: session.remote_as,
                expected_prefixes: session.expected_prefixes,
                reason: session.reason.clone(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::thread;

    use super::*;
    use crate::environment::read_environment;

    #[test]
    fn the_reach_error_text_holds_the_address_without_its_login() {
        let text = Error::Reach {
            url: "http://nobs-t-x:nobs-t-not-a-secret@127.0.0.1:1/".to_string(),
            reason: "connection refused".to_string(),
        }
        .to_string();

        assert!(!text.contains("nobs-t-x"), "{text}");
        assert!(!text.contains("nobs-t-not-a-secret"), "{text}");
        assert!(text.contains("127.0.0.1:1"), "{text}");
    }

    const FILE_ENVIRONMENT: &str = r#"name = "nobs-t-one"
[sot]
backend = "file"
path = "containerlab/lab_vars.yml"
"#;

    fn book_lab() -> Fixed {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/book-lab/containerlab/lab_vars.yml");
        let text = fs::read_to_string(path).unwrap();
        Fixed::from_lab_vars(&lab_vars::read(&text).unwrap())
    }

    fn text(value: &str) -> Option<String> {
        Some(value.to_string())
    }

    fn expected_device(name: &str, address: &str, peer: &str, remote_as: i64) -> Device {
        Device {
            name: name.to_string(),
            kind: None,
            site: text("lab"),
            role: text("edge"),
            asn: None,
            maintenance: false,
            interfaces: vec![Interface {
                name: "ethernet-1/1".to_string(),
                role: text("nobs-t-peer"),
                address: text(address),
                expected_state: text("up"),
            }],
            sessions: vec![Session {
                peer: peer.to_string(),
                afi_safi: text("ipv4-unicast"),
                expected_state: text("established"),
                remote_as: Some(remote_as),
                expected_prefixes: None,
                reason: None,
            }],
        }
    }

    #[test]
    fn fixed_from_the_book_lab_gives_its_two_devices_in_file_order_with_everything_placed() {
        assert_eq!(
            book_lab().devices(),
            Ok(vec![
                expected_device("nobs-t-srl1", "192.0.2.0/31", "192.0.2.1", 65002),
                expected_device("nobs-t-srl2", "192.0.2.1/31", "192.0.2.0", 65001),
            ])
        );
    }

    #[test]
    fn fixed_device_finds_a_device_by_name_and_an_unknown_name_is_not_found() {
        let fixed = book_lab();

        assert_eq!(
            fixed.device("nobs-t-srl2"),
            Ok(Some(fixed.devices().unwrap()[1].clone()))
        );
        assert_eq!(fixed.device("srl9"), Ok(None));
        assert_eq!(
            fixed.set_maintenance("srl9", true),
            Err(Error::NotFound {
                kind: "device".to_string(),
                device: "srl9".to_string()
            })
        );
    }

    #[test]
    fn fixed_set_maintenance_returns_the_previous_state_and_the_next_read_shows_the_flip() {
        let fixed = book_lab();

        assert_eq!(
            fixed.set_maintenance("nobs-t-srl1", true),
            Ok(Maintenance { previous: false })
        );
        assert!(fixed.device("nobs-t-srl1").unwrap().unwrap().maintenance);
        assert!(!fixed.device("nobs-t-srl2").unwrap().unwrap().maintenance);
        assert_eq!(
            fixed.set_maintenance("nobs-t-srl1", false),
            Ok(Maintenance { previous: true })
        );
        assert!(!fixed.device("nobs-t-srl1").unwrap().unwrap().maintenance);
    }

    #[test]
    fn a_boxed_source_moves_into_a_thread_and_reads_there() {
        let source: Box<dyn SourceOfTruth> = Box::new(book_lab());

        let names = thread::spawn(move || {
            source
                .devices()
                .unwrap()
                .into_iter()
                .map(|device| device.name)
                .collect::<Vec<_>>()
        })
        .join()
        .unwrap();

        assert_eq!(names, ["nobs-t-srl1", "nobs-t-srl2"]);
    }

    struct VarsFile(PathBuf);

    impl VarsFile {
        fn new(tag: &str) -> VarsFile {
            let folder =
                std::env::temp_dir().join(format!("nobs-lab-vars-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            let file = VarsFile(folder.join("lab_vars.yml"));
            file.write(&book_lab_text());
            file
        }

        fn write(&self, text: &str) {
            fs::write(&self.0, text).unwrap();
        }
    }

    impl Drop for VarsFile {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    fn book_lab_text() -> String {
        fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/book-lab/containerlab/lab_vars.yml"),
        )
        .unwrap()
    }

    fn names(source: &dyn SourceOfTruth) -> Vec<String> {
        source
            .devices()
            .unwrap()
            .into_iter()
            .map(|device| device.name)
            .collect()
    }

    #[test]
    fn a_lab_vars_file_reads_the_file_again_on_every_call() {
        let file = VarsFile::new("edit");
        let source = FileSource::new(&file.0);
        assert_eq!(source.devices(), book_lab().devices());
        assert_eq!(names(&source), ["nobs-t-srl1", "nobs-t-srl2"]);

        file.write(&book_lab_text().replace("nobs-t-srl2", "nobs-t-srl3"));

        assert_eq!(names(&source), ["nobs-t-srl1", "nobs-t-srl3"]);
        assert_eq!(source.device("nobs-t-srl2"), Ok(None));
        assert!(source.device("nobs-t-srl3").unwrap().is_some());
        assert_eq!(source.node_vars("nobs-t-srl2"), Ok(None));
        assert!(source.node_vars("nobs-t-srl3").unwrap().is_some());
    }

    #[test]
    fn a_lab_vars_file_broken_after_the_start_gives_its_path_and_error_until_it_is_mended() {
        let file = VarsFile::new("broken");
        let source = FileSource::new(&file.0);
        file.write("nodes: [\n");
        let words = format!(
            "{}: {}",
            file.0.display(),
            lab_vars::read("nodes: [\n").unwrap_err()
        );

        assert_eq!(source.devices(), Err(Error::File(words.clone())));
        assert_eq!(
            source.device("nobs-t-srl1"),
            Err(Error::File(words.clone()))
        );
        assert_eq!(
            source.node_vars("nobs-t-srl1"),
            Err(Error::File(words.clone()))
        );
        assert_eq!(source.devices().unwrap_err().to_string(), words);

        file.write(&book_lab_text());
        assert_eq!(names(&source), ["nobs-t-srl1", "nobs-t-srl2"]);
    }

    #[test]
    fn a_lab_vars_file_broken_at_the_start_gives_its_path_and_error_until_it_is_mended() {
        let file = VarsFile::new("broken-start");
        file.write("nodes: [\n");
        let words = format!(
            "{}: {}",
            file.0.display(),
            lab_vars::read("nodes: [\n").unwrap_err()
        );

        let source = FileSource::new(&file.0);

        assert_eq!(source.devices(), Err(Error::File(words)));
        file.write(&book_lab_text());
        assert_eq!(names(&source), ["nobs-t-srl1", "nobs-t-srl2"]);
    }

    fn fixture(relative: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures")
            .join(relative)
    }

    fn kinds(source: &dyn SourceOfTruth) -> Vec<(String, Option<String>)> {
        source
            .devices()
            .unwrap()
            .into_iter()
            .map(|device| (device.name, device.kind))
            .collect()
    }

    fn pair(name: &str, kind: &str) -> (String, Option<String>) {
        (name.to_string(), Some(kind.to_string()))
    }

    #[test]
    fn open_with_no_data_file_makes_no_connection_and_gives_no_device() {
        let mut environment = read_environment(FILE_ENVIRONMENT, "lab").unwrap();
        environment.sot.backend = Backend::NoFile;

        let (line, source) = open(
            &environment,
            Path::new("/nowhere"),
            Some("http://infrahub-server:8000"),
            None,
            None,
            &|_| None,
        );

        assert_eq!(line, None);
        assert_eq!(source.unwrap().devices(), Ok(Vec::new()));
    }

    #[test]
    fn a_topology_file_gives_each_node_as_a_device_with_its_kind_and_no_template_data() {
        let source = FileSource::new(&fixture("device-lab/containerlab/lab.clab.yml"));
        assert_eq!(
            kinds(&source),
            [
                pair("nobs-t-ceos1", "ceos"),
                pair("nobs-t-srl1", "nokia_srlinux"),
                pair("nobs-t-srl2", "srl"),
            ]
        );
        let device = source.device("nobs-t-srl1").unwrap().unwrap();
        assert_eq!((device.site, device.role), (None, None));
        assert_eq!(source.node_vars("nobs-t-srl1"), Err(Error::NoTemplateData));

        let source = FileSource::new(&fixture("labcli-yaml/containerlab/lab.clab.yaml"));
        assert_eq!(
            kinds(&source),
            [
                pair("nobs-t-srl1", "nokia_srlinux"),
                pair("nobs-t-srl2", "nokia_srlinux"),
            ]
        );
    }

    #[test]
    fn a_project_file_gives_the_devices_and_template_data_of_its_vars() {
        let source = FileSource::new(&fixture("project-two-node/nobs_project.yml"));
        let expected = Fixed::from_lab_vars(
            &lab_vars::read(
                &fs::read_to_string(fixture("project-two-node/expected/lab_vars.yml")).unwrap(),
            )
            .unwrap(),
        );
        assert_eq!(source.devices(), expected.devices());
        assert_eq!(names(&source), ["nobs-t-srl1", "nobs-t-srl2"]);
        assert_eq!(
            source.node_vars("nobs-t-srl1"),
            expected.node_vars("nobs-t-srl1")
        );
        assert!(source.node_vars("nobs-t-srl1").unwrap().is_some());
    }

    #[test]
    fn the_format_comes_from_what_the_file_holds_not_from_its_name() {
        let file = VarsFile::new("by-content");
        let devices = file.0.with_file_name("devices.yml");
        fs::copy(fixture("device-lab/containerlab/lab.clab.yml"), &devices).unwrap();
        let project = file.0.with_file_name("lab.clab.yml");
        fs::copy(fixture("project-two-node/nobs_project.yml"), &project).unwrap();

        assert_eq!(
            names(&FileSource::new(&devices)),
            ["nobs-t-ceos1", "nobs-t-srl1", "nobs-t-srl2"]
        );
        assert!(FileSource::new(&project)
            .node_vars("nobs-t-srl2")
            .unwrap()
            .is_some());
        assert_eq!(FileSource::new(&file.0).devices(), book_lab().devices());
    }

    fn refused(tag: &str, text: &str) {
        let file = VarsFile::new(tag);
        file.write(text);
        assert_eq!(
            FileSource::new(&file.0).devices(),
            Err(Error::File(format!("{}: {NOT_A_SOURCE}", file.0.display())))
        );
    }

    #[test]
    fn a_compose_file_is_not_a_source_of_truth_file() {
        refused(
            "compose",
            "services:\n  grafana:\n    image: grafana/grafana\n",
        );
    }

    #[test]
    fn a_topology_with_a_misspelt_topology_key_is_not_a_source_of_truth_file() {
        refused(
            "misspelt",
            "name: lab\ntopolgy:\n  nodes:\n    srl1:\n      kind: nokia_srlinux\n",
        );
    }

    #[test]
    fn a_project_file_without_vars_is_not_a_source_of_truth_file() {
        refused("no-vars", "name: lab\ntopology_file: lab.clab.yml\n");
    }

    #[test]
    fn a_lab_vars_file_with_an_empty_nodes_key_gives_no_device() {
        let file = VarsFile::new("empty-nodes");
        file.write("nodes:\n");
        assert_eq!(FileSource::new(&file.0).devices(), Ok(Vec::new()));
    }

    #[test]
    fn a_missing_file_is_an_error_naming_its_path() {
        let path = fixture("book-lab/devices.yml");
        let error = FileSource::new(&path).devices().unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("{}: ", path.display())),
            "{error}"
        );
    }

    #[test]
    fn named_says_infrahub_or_the_file_as_written() {
        let environment = read_environment(FILE_ENVIRONMENT, "lab").unwrap();
        assert_eq!(
            named(&environment.sot.backend),
            "file containerlab/lab_vars.yml"
        );
        let infrahub = Backend::Infrahub {
            load_from: None,
            schema: None,
        };
        assert_eq!(named(&infrahub), "Infrahub");
    }

    #[test]
    fn open_for_a_file_source_makes_no_connection_reads_the_file_and_refuses_maintenance() {
        let environment = read_environment(FILE_ENVIRONMENT, "lab").unwrap();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/book-lab");

        let (line, source) = open(
            &environment,
            &dir,
            Some("http://infrahub-server:8000"),
            None,
            None,
            &|_| None,
        );

        assert_eq!(line, None);
        let source = source.unwrap();
        assert_eq!(source.devices(), book_lab().devices());
        assert_eq!(source.device("srl1"), Ok(None));
        assert_eq!(
            source
                .set_maintenance("nobs-t-srl1", true)
                .unwrap_err()
                .to_string(),
            "this environment's source of truth is a file, which cannot hold the maintenance flag"
        );
    }
}
