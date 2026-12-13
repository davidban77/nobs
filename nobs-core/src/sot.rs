use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::environment::{Backend, Environment};
use crate::infrahub;
use crate::lab_vars::{self, LabVars};
use crate::render::NodeVars;

const BODY_CUT: usize = 200;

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
    NoSource,
    MaintenanceInFile,
    NoTemplateData,
    LabVars(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Reach { url, reason } => write!(f, "cannot reach {url}: {reason}"),
            Error::Status { status, path, body } => {
                let body: String = body.chars().take(BODY_CUT).collect();
                write!(f, "the source of truth answered {status} on {path}: {body}")
            }
            Error::Graphql(message) => write!(f, "the source of truth: {message}"),
            Error::NotReady(kinds) => write!(
                f,
                "workshop schema kinds {} not visible to the source of truth after 30 s",
                kinds.join(", ")
            ),
            Error::NotFound { kind, device } => {
                write!(f, "{kind} {device} not found in the source of truth.")
            }
            Error::NoSource => write!(f, "this lab has no source of truth"),
            Error::MaintenanceInFile => write!(
                f,
                "this environment's source of truth is a file, which cannot hold the maintenance flag"
            ),
            Error::NoTemplateData => write!(f, "the source of truth gives no data for templates"),
            Error::LabVars(text) => f.write_str(text),
        }
    }
}

pub struct Fixed {
    devices: Mutex<Vec<Device>>,
    vars: Vec<(String, NodeVars)>,
}

impl Fixed {
    pub fn from_lab_vars(vars: &LabVars) -> Fixed {
        Fixed {
            devices: Mutex::new(vars.devices.iter().map(device_from).collect()),
            vars: vars
                .devices
                .iter()
                .map(|device| (device.name.clone(), device.vars.clone()))
                .collect(),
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
            .iter()
            .find(|(device, _)| device == name)
            .map(|(_, vars)| vars.clone()))
    }
}

pub struct LabVarsFile {
    path: PathBuf,
}

impl LabVarsFile {
    pub fn new(path: &Path) -> LabVarsFile {
        LabVarsFile {
            path: path.to_path_buf(),
        }
    }

    fn fixed(&self) -> Result<Fixed, Error> {
        read_lab_vars(&self.path)
            .map(|vars| Fixed::from_lab_vars(&vars))
            .map_err(Error::LabVars)
    }
}

impl SourceOfTruth for LabVarsFile {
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

pub fn source_or_error<S>(source: Option<S>) -> Result<S, String> {
    source.ok_or_else(|| Error::NoSource.to_string())
}

fn read_lab_vars(path: &Path) -> Result<LabVars, String> {
    read_text(path).and_then(|text| lab_vars::read(&text).map_err(|error| at(path, error)))
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| at(path, error))
}

fn at(path: &Path, error: impl fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

pub fn open(
    environment: &Environment,
    dir: &Path,
    address: Option<&str>,
    token: Option<&str>,
    kind: Option<&str>,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> (Option<String>, Result<Box<dyn SourceOfTruth>, String>) {
    if let Backend::File { path } = &environment.sot.backend {
        return (None, Ok(Box::new(LabVarsFile::new(&dir.join(path)))));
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
        kind: None,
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
        let source = LabVarsFile::new(&file.0);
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
        let source = LabVarsFile::new(&file.0);
        file.write("nodes: [\n");
        let words = format!(
            "{}: {}",
            file.0.display(),
            lab_vars::read("nodes: [\n").unwrap_err()
        );

        assert_eq!(source.devices(), Err(Error::LabVars(words.clone())));
        assert_eq!(
            source.device("nobs-t-srl1"),
            Err(Error::LabVars(words.clone()))
        );
        assert_eq!(
            source.node_vars("nobs-t-srl1"),
            Err(Error::LabVars(words.clone()))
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

        let source = LabVarsFile::new(&file.0);

        assert_eq!(source.devices(), Err(Error::LabVars(words)));
        file.write(&book_lab_text());
        assert_eq!(names(&source), ["nobs-t-srl1", "nobs-t-srl2"]);
    }

    #[test]
    fn a_missing_source_gives_the_no_source_words() {
        assert_eq!(source_or_error(Some(7)), Ok(7));
        assert_eq!(
            source_or_error::<u8>(None),
            Err("this lab has no source of truth".to_string())
        );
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
