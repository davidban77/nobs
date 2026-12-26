use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "../../tests/support/stub.rs"]
mod stub;

#[path = "support/common.rs"]
mod common;

use common::{closed_port_url, copy_tree, fixture, fixture_path, stderr, stdout};
use stub::Stub;

const TOKEN: &str = "secret-token";
const GRAPHQL: &str = "/graphql/main";
const HEADER: &str = "NAME  KIND  SITE  ROLE  MAINT\n";
const FILE_NOT_FOUND: &str = "device not found in the sot (file lab_vars.yml)";
const FILE_MAINTENANCE: &str =
    "this environment's source of truth is a file, which cannot hold the maintenance flag";
const FILE_DEVICES: &str =
    "NAME  KIND  SITE  ROLE  MAINT\nsrl1  —     lab   edge  no\nsrl2  —     lab   edge  no\n";
const NO_EDGES: &str = r#"{"data":{"WorkshopDevice":{"edges":[]}}}"#;
const TWO_DEVICES: &str = r#"{"data":{"WorkshopDevice":{"edges":[{"node":{"name":{"value":"srl1"},"maintenance":{"value":true},"site_name":{"value":"lab"},"role":{"value":"edge"}}},{"node":{"name":{"value":"srl2"},"maintenance":{"value":false},"site_name":{"value":"lab"},"role":{"value":"edge"}}}]}}}"#;
const NO_STREAMS: &str = r#"{"status":"success","data":{"resultType":"streams","result":[]}}"#;
const NO_SERIES: &str = r#"{"status":"success","data":{"resultType":"vector","result":[]}}"#;

struct Copy(PathBuf);

impl Copy {
    fn new(name: &str, env: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-devices-{name}"));
        let _ = fs::remove_dir_all(&root);
        copy_tree(&fixture(), &root.join("nobs-t-one"));
        let copy = Self(root.canonicalize().unwrap());
        fs::write(copy.dir().join(".env"), env).unwrap();
        copy
    }

    fn with_file_source(name: &str, env: &str) -> Self {
        let copy = Self::new(name, env);
        let path = copy.dir().join("nobs.toml");
        let settings = fs::read_to_string(&path).unwrap().replace(
            "backend = \"infrahub\"\nschema = \"infrahub/schema.yml\"\n",
            "backend = \"file\"\npath = \"lab_vars.yml\"\n",
        );
        assert!(settings.contains("backend = \"file\""), "{settings}");
        fs::write(path, settings).unwrap();
        copy
    }

    fn dir(&self) -> PathBuf {
        self.0.join("nobs-t-one")
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct FileSource {
    copy: Copy,
    infrahub: Stub,
    sonda: Stub,
    observability: Stub,
}

impl FileSource {
    fn new(name: &str) -> Self {
        let infrahub = Stub::start(&[("POST", GRAPHQL, 200, TWO_DEVICES)]);
        let sonda = Stub::start(&[("POST", "/events", 200, "{}")]);
        let observability = Stub::start(&[
            ("GET", "/api/v1/query*", 200, NO_SERIES),
            ("GET", "/loki/api/v1/query_range?*", 200, NO_STREAMS),
        ]);
        let env = format!(
            "INFRAHUB_ADDRESS={}\nINFRAHUB_API_TOKEN={TOKEN}\nSONDA_SERVER_URL={}\nPROMETHEUS_URL={}\nLOKI_URL={}\n",
            infrahub.url(),
            sonda.url(),
            observability.url(),
            observability.url()
        );
        Self {
            copy: Copy::with_file_source(name, &env),
            infrahub,
            sonda,
            observability,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        run(&self.copy, args)
    }
}

fn run(copy: &Copy, args: &[&str]) -> Output {
    run_in(&copy.dir(), args)
}

fn run_in(dir: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nobs"));
    command.arg("--yes");
    command.args(args).current_dir(dir);
    for name in [
        "INFRAHUB_ADDRESS",
        "INFRAHUB_API_TOKEN",
        "SONDA_SERVER_URL",
        "SONDA_API_KEY",
        "SONDA_LOKI_SINK_URL",
        "PROMETHEUS_URL",
        "LOKI_URL",
        "METRICS_URL",
        "LOGS_URL",
        "NOBS_ENVIRONMENT",
    ] {
        command.env_remove(name);
    }
    command.output().unwrap()
}

fn infrahub_env(url: &str) -> String {
    format!("INFRAHUB_ADDRESS={url}\nINFRAHUB_API_TOKEN={TOKEN}\n")
}

#[test]
fn devices_prints_the_header_then_one_row_per_device_with_a_dash_for_a_missing_value() {
    let infrahub = Stub::start(&[("POST", GRAPHQL, 200, TWO_DEVICES)]);
    let copy = Copy::new("two-devices", &infrahub_env(infrahub.url()));

    let output = run(&copy, &["devices"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    assert_eq!(
        stdout(&output),
        format!("{HEADER}srl1  —     lab   edge  yes\nsrl2  —     lab   edge  no\n")
    );
    assert_eq!(infrahub.requests().len(), 1);
}

#[test]
fn devices_shows_the_kind_infrahub_gives_and_a_dash_for_a_device_without_one() {
    let answer = TWO_DEVICES.replacen(
        r#""name":{"value":"srl1"},"#,
        r#""name":{"value":"srl1"},"kind":{"value":"nokia_srlinux"},"#,
        1,
    );
    let infrahub = Stub::start(&[("POST", GRAPHQL, 200, &answer)]);
    let copy = Copy::new("infrahub-kind", &infrahub_env(infrahub.url()));

    let output = run(&copy, &["devices"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    assert_eq!(
        stdout(&output),
        "NAME  KIND           SITE  ROLE  MAINT\nsrl1  nokia_srlinux  lab   edge  yes\nsrl2  —              lab   edge  no\n"
    );
}

#[test]
fn devices_under_a_file_source_shows_the_kind_of_the_file_and_a_dash_for_a_device_without_one() {
    let lab = FileSource::new("file-kind");
    fs::write(
        lab.copy.dir().join("lab_vars.yml"),
        "nodes:\n  srl1:\n    kind: nokia_srlinux\n  srl2: {}\n",
    )
    .unwrap();

    let output = lab.run(&["devices"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    assert_eq!(
        stdout(&output),
        "NAME  KIND           SITE  ROLE  MAINT\nsrl1  nokia_srlinux  lab   edge  no\nsrl2  —              lab   edge  no\n"
    );
    assert_eq!(lab.infrahub.requests().len(), 0);
}

#[test]
fn devices_prints_the_header_alone_when_the_source_has_no_device() {
    let infrahub = Stub::start(&[("POST", GRAPHQL, 200, NO_EDGES)]);
    let copy = Copy::new("no-device", &infrahub_env(infrahub.url()));

    let output = run(&copy, &["devices"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    assert_eq!(stdout(&output), HEADER);
}

#[test]
fn devices_prints_the_error_alone_and_exits_1_when_infrahub_cannot_be_reached() {
    let closed = closed_port_url();
    let copy = Copy::new("closed-port", &infrahub_env(&closed));

    let output = run(&copy, &["devices"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).starts_with(&format!("nobs: cannot reach {closed}: ")),
        "{}",
        stderr(&output)
    );
}

#[test]
fn devices_under_a_file_source_lists_the_file_and_asks_infrahub_nothing() {
    let lab = FileSource::new("file-devices");

    let output = lab.run(&["devices"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    assert_eq!(stdout(&output), FILE_DEVICES);
    assert_eq!(lab.infrahub.requests().len(), 0);
}

#[test]
fn evidence_under_a_file_source_reads_the_file_and_asks_infrahub_nothing() {
    let lab = FileSource::new("file-evidence");

    let output = lab.run(&["workshop", "evidence", "srl1", "10.1.99.2"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    let text = stdout(&output);
    let blocks: Vec<&str> = text.trim().split("\n\n").collect();
    assert_eq!(blocks.len(), 4, "{text}");
    assert!(
        blocks[0].starts_with("Source of truth (file lab_vars.yml)\n"),
        "{text}"
    );
    assert!(
        blocks[0].contains("\ndevice          srl1   site=lab  role=edge\n"),
        "{text}"
    );
    assert_eq!(lab.infrahub.requests().len(), 0);
    assert_eq!(lab.observability.requests().len(), 7);

    let output = lab.run(&["workshop", "evidence", "srl9", "10.1.99.2"]);

    let text = stdout(&output);
    let blocks: Vec<&str> = text.trim().split("\n\n").collect();
    assert_eq!(blocks[0], format!("Source of truth\n{FILE_NOT_FOUND}."));
    assert_eq!(
        blocks[3],
        format!("Policy hint\ndecision: stop\nreason  : {FILE_NOT_FOUND}")
    );
    assert_eq!(lab.infrahub.requests().len(), 0);
}

#[test]
fn maintenance_under_a_file_source_is_refused_exits_1_and_posts_nothing_to_sonda() {
    let lab = FileSource::new("file-maintenance");

    for args in [
        &["maintenance", "-d", "srl1"][..],
        &["action", "run", "maintenance", "-d", "srl1"],
    ] {
        let output = lab.run(args);

        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(stdout(&output), "");
        assert_eq!(stderr(&output), format!("nobs: {FILE_MAINTENANCE}\n"));
        assert_eq!(lab.infrahub.requests().len(), 0);
        assert_eq!(lab.sonda.requests().len(), 0);
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-devices-{name}"));
        let _ = fs::remove_dir_all(&root);
        for (to, from) in files {
            let path = root.join(to);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::copy(fixture_path(from), path).unwrap();
        }
        Self(root)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn listed(dir: &Path) -> String {
    let output = run_in(dir, &["devices"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    stdout(&output)
}

const BOOK_DEVICES: &str = "NAME         KIND  SITE  ROLE  MAINT\nnobs-t-srl1  —     lab   edge  no\nnobs-t-srl2  —     lab   edge  no\n";
const NO_FILE: &str = "no source of truth file here; add containerlab/lab_vars.yml or a nobs.toml with a [sot] block\n";

#[test]
fn devices_in_a_book_lab_a_project_and_a_compose_lab_list_their_lab_vars_or_project_file() {
    let compose = Folder::new(
        "compose-lab-vars",
        &[
            ("docker-compose.yml", "one-service/docker-compose.yml"),
            (
                "containerlab/lab_vars.yml",
                "book-lab/containerlab/lab_vars.yml",
            ),
        ],
    );
    for dir in [
        fixture_path("book-lab"),
        fixture_path("book-lab/chapters/ch1"),
        fixture_path("project-two-node"),
        compose.0.clone(),
    ] {
        assert_eq!(listed(&dir), BOOK_DEVICES, "{dir:?}");
    }
}

#[test]
fn devices_from_a_topology_list_each_node_with_its_kind() {
    let alone = Folder::new(
        "topology-only",
        &[(
            "containerlab/lab.clab.yml",
            "device-lab/containerlab/lab.clab.yml",
        )],
    );
    let three = "NAME          KIND           SITE  ROLE  MAINT\nnobs-t-ceos1  ceos           —     —     no\nnobs-t-srl1   nokia_srlinux  —     —     no\nnobs-t-srl2   srl            —     —     no\n";
    let two = "NAME         KIND           SITE  ROLE  MAINT\nnobs-t-srl1  nokia_srlinux  —     —     no\nnobs-t-srl2  nokia_srlinux  —     —     no\n";
    assert_eq!(listed(&alone.0), three);
    assert_eq!(listed(&fixture_path("device-lab")), three);
    assert_eq!(listed(&fixture_path("labcli-yaml")), two);
    assert_eq!(listed(&fixture_path("labcli-example")), two);
}

#[test]
fn devices_in_a_folder_with_no_data_file_print_the_header_and_how_to_add_one() {
    assert_eq!(
        listed(&fixture_path("one-service")),
        format!("{HEADER}{NO_FILE}")
    );
}

#[test]
fn devices_with_a_missing_file_named_in_nobs_toml_is_an_error_naming_it() {
    let lab = Folder::new("named-missing", &[("nobs.toml", "labcli-yaml/nobs.toml")]);
    let path = lab.0.join("containerlab/lab.clab.yaml");

    let output = run_in(&lab.0, &["devices"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).starts_with(&format!("nobs: {}: ", path.display())),
        "{}",
        stderr(&output)
    );
}
