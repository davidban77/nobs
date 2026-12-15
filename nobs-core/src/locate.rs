use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::environment::{
    derived_environment, folder_of, read_environment, read_environment_file, Backend, Environment,
    Host,
};
use crate::lab;
use crate::project;

pub const FILE: &str = "nobs.toml";

pub const LAB_VARS: &str = "containerlab/lab_vars.yml";

#[derive(Debug, Clone, PartialEq)]
pub enum LocateError {
    NotFound,
    NotAt(PathBuf),
    Settings { path: PathBuf, reason: String },
}

impl fmt::Display for LocateError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "no environment found from here"),
            Self::NotAt(path) => write!(f, "no environment at {}", path.display()),
            Self::Settings { path, reason } => write!(f, "{}: {reason}", path.display()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Environment(Environment),
    BookLab(Option<Environment>),
    LabcliLab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nodes {
    Chapters,
    Project,
    Topology,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Located {
    pub dir: PathBuf,
    pub kind: Kind,
}

impl Located {
    pub fn compose(&self, scenario: Option<&str>) -> PathBuf {
        if let Some(name) = scenario {
            return self
                .dir
                .join("chapters")
                .join(name)
                .join("docker-compose.yml");
        }
        match self
            .file_environment()
            .map(|environment| &environment.services.host)
        {
            Some(Host::Compose { file, .. }) => self.dir.join(file),
            _ => self.dir.join("docker-compose.yml"),
        }
    }

    pub fn nodes(&self) -> Option<Nodes> {
        match self.kind {
            Kind::BookLab(_) => Some(Nodes::Chapters),
            _ if self.has_project() => Some(Nodes::Project),
            _ => self.topology().is_file().then_some(Nodes::Topology),
        }
    }

    pub fn topology(&self) -> PathBuf {
        if self.has_project() {
            return self.dir.join(project::TOPOLOGY);
        }
        if let Some(file) = self
            .file_environment()
            .and_then(|environment| environment.devices.topology.as_ref())
        {
            return self.dir.join(file);
        }
        if matches!(self.kind, Kind::BookLab(_)) {
            return self.dir.join("containerlab/lab.yml");
        }
        hand_written_topology(&self.dir)
    }

    fn has_project(&self) -> bool {
        !matches!(self.kind, Kind::BookLab(_)) && self.dir.join(project::FILE).is_file()
    }

    pub fn project(&self) -> Option<&str> {
        let setting = match self
            .file_environment()
            .map(|environment| &environment.services.host)
        {
            Some(Host::Compose { project, .. }) => project.as_deref(),
            _ => None,
        };
        setting.or(self.book_default(lab::PROJECT))
    }

    pub fn network(&self) -> Option<&str> {
        let setting = self
            .file_environment()
            .and_then(|environment| environment.devices.network.as_deref());
        setting.or(self.book_default(lab::NETWORK))
    }

    pub fn environment(&self) -> Environment {
        match self.file_environment() {
            Some(environment) => environment.clone(),
            None => derived_environment(&folder_of(&self.dir.join(FILE)), self.derived_backend()),
        }
    }

    fn derived_backend(&self) -> Backend {
        let topology = topology_in(&self.dir);
        let path = if matches!(self.kind, Kind::BookLab(_)) {
            PathBuf::from(LAB_VARS)
        } else if self.has_project() {
            PathBuf::from(project::FILE)
        } else if self.dir.join(LAB_VARS).is_file() {
            PathBuf::from(LAB_VARS)
        } else if self.dir.join(&topology).is_file() {
            topology
        } else {
            return Backend::NoFile;
        };
        Backend::File { path }
    }

    fn file_environment(&self) -> Option<&Environment> {
        match &self.kind {
            Kind::Environment(environment) => Some(environment),
            Kind::BookLab(environment) => environment.as_ref(),
            Kind::LabcliLab => None,
        }
    }

    fn book_default(&self, name: &'static str) -> Option<&'static str> {
        matches!(self.kind, Kind::BookLab(_)).then_some(name)
    }
}

type Marker = fn(&Path) -> Result<Option<Kind>, LocateError>;

const MARKERS: [Marker; 5] = [
    environment_file,
    book_lab_layout,
    project_file,
    labcli_lab_layout,
    topology_file,
];

fn hand_written_topology(dir: &Path) -> PathBuf {
    dir.join(topology_in(dir))
}

fn topology_in(dir: &Path) -> PathBuf {
    let yaml = Path::new("containerlab/lab.clab.yaml");
    if dir.join(yaml).is_file() {
        yaml.to_path_buf()
    } else {
        PathBuf::from("containerlab/lab.clab.yml")
    }
}

fn environment_file(dir: &Path) -> Result<Option<Kind>, LocateError> {
    let file = dir.join(FILE);
    if !file.is_file() {
        return Ok(None);
    }
    let environment = fs::read_to_string(&file)
        .map_err(|error| error.to_string())
        .and_then(|text| read_environment(&text, &folder_of(&file)))
        .map(|environment| Environment {
            file: Some(file.clone()),
            ..environment
        })
        .map_err(|reason| LocateError::Settings {
            path: file.clone(),
            reason,
        })?;
    Ok(Some(if has_book_layout(dir) {
        Kind::BookLab(Some(environment))
    } else {
        Kind::Environment(environment)
    }))
}

fn has_book_layout(dir: &Path) -> bool {
    dir.join("chapters").is_dir() && dir.join("containerlab/lab.yml").is_file()
}

fn book_lab_layout(dir: &Path) -> Result<Option<Kind>, LocateError> {
    Ok(has_book_layout(dir).then_some(Kind::BookLab(None)))
}

fn project_file(dir: &Path) -> Result<Option<Kind>, LocateError> {
    Ok(dir.join(project::FILE).is_file().then_some(Kind::LabcliLab))
}

fn labcli_lab_layout(dir: &Path) -> Result<Option<Kind>, LocateError> {
    Ok(dir
        .join("docker-compose.yml")
        .is_file()
        .then_some(Kind::LabcliLab))
}

fn topology_file(dir: &Path) -> Result<Option<Kind>, LocateError> {
    Ok(hand_written_topology(dir)
        .is_file()
        .then_some(Kind::LabcliLab))
}

pub fn locate(start: &Path, given: Option<&Path>) -> Result<Located, LocateError> {
    if let Some(dir) = given {
        for marker in MARKERS {
            if let Some(kind) = marker(dir)? {
                return Ok(Located {
                    dir: dir.to_path_buf(),
                    kind,
                });
            }
        }
        return Err(LocateError::NotAt(dir.to_path_buf()));
    }
    for marker in MARKERS {
        for dir in start.ancestors() {
            if let Some(kind) = marker(dir)? {
                return Ok(Located {
                    dir: dir.to_path_buf(),
                    kind,
                });
            }
        }
    }
    Err(LocateError::NotFound)
}

pub fn find_environments(start: &Path) -> Vec<(String, String, PathBuf)> {
    let mut found = Vec::new();
    if let Ok(located) = locate(start, None) {
        if let Some(environment) = located.file_environment() {
            found.push((
                environment.name.clone(),
                environment.title.clone(),
                located.dir.clone(),
            ));
        }
    }
    for child in entries(start) {
        for dir in entries(&child).into_iter().chain([child]) {
            if let Ok(environment) = read_environment_file(&dir.join(FILE)) {
                found.push((environment.name, environment.title, dir));
            }
        }
    }
    found.sort();
    found
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("nobs-locate-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn dir(&self, relative: &str) -> PathBuf {
            let dir = self.0.join(relative);
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn file(&self, relative: &str, text: &str) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn book_lab(&self, relative: &str) -> PathBuf {
            self.file(&format!("{relative}/chapters/ch1/docker-compose.yml"), "");
            self.file(&format!("{relative}/containerlab/lab.yml"), "");
            self.0.join(relative)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const FILE_SOT: &str = "[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n";

    fn fixture(relative: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures")
            .join(relative)
    }

    fn environment_text() -> String {
        fs::read_to_string(fixture("env-one/nobs.toml")).unwrap()
    }

    #[test]
    fn an_environment_is_found_from_two_levels_below_it() {
        let scratch = Scratch::new("two-below");
        scratch.file("ws/nobs.toml", &environment_text());
        let start = scratch.dir("ws/a/b");
        let located = locate(&start, None).unwrap();
        assert_eq!(located.dir, scratch.0.join("ws"));
        assert!(matches!(located.kind, Kind::Environment(_)), "{located:?}");
    }

    #[test]
    fn the_folder_name_is_the_name_of_an_environment_without_one() {
        let scratch = Scratch::new("folder-name");
        scratch.file("my-lab/nobs.toml", FILE_SOT);
        let located = locate(&scratch.0.join("my-lab"), None).unwrap();
        let Kind::Environment(environment) = located.kind else {
            panic!("{located:?}");
        };
        assert_eq!(environment.name, "my-lab");
    }

    #[test]
    fn an_old_nobs_toml_with_kind_is_refused_naming_its_path() {
        let scratch = Scratch::new("kind");
        let file = scratch.file("ws/nobs.toml", "kind = \"lab\"\nproject = \"p\"\n");
        assert_eq!(
            locate(&scratch.0.join("ws"), None).unwrap_err().to_string(),
            format!(
                "{}: kind: no longer used; nobs.toml now describes an environment",
                file.display()
            )
        );
    }

    #[test]
    fn a_book_lab_uses_the_chapter_compose_file_and_lab_yml() {
        let scratch = Scratch::new("book");
        let book = scratch.book_lab("book");
        let located = locate(&book, None).unwrap();
        assert_eq!(located.kind, Kind::BookLab(None));
        assert_eq!(
            located.compose(Some("ch1")),
            book.join("chapters/ch1/docker-compose.yml")
        );
        assert_eq!(located.topology(), book.join("containerlab/lab.yml"));
    }

    #[test]
    fn a_labcli_lab_prefers_lab_clab_yaml_and_falls_back_to_lab_clab_yml() {
        let scratch = Scratch::new("labcli");
        let lab = scratch.dir("lab");
        scratch.file("lab/docker-compose.yml", "");
        scratch.file("lab/containerlab/lab.clab.yml", "");
        let located = locate(&lab, None).unwrap();
        assert_eq!(located.kind, Kind::LabcliLab);
        assert_eq!(located.compose(None), lab.join("docker-compose.yml"));
        assert_eq!(located.topology(), lab.join("containerlab/lab.clab.yml"));
        scratch.file("lab/containerlab/lab.clab.yaml", "");
        assert_eq!(located.topology(), lab.join("containerlab/lab.clab.yaml"));
    }

    #[test]
    fn an_environment_file_overrides_compose_topology_project_and_network() {
        let scratch = Scratch::new("overrides");
        let lab = scratch.dir("lab");
        scratch.file("lab/docker-compose.yml", "");
        scratch.file(
            "lab/nobs.toml",
            &format!("{FILE_SOT}[devices]\ntopology = \"t/x.yml\"\nnetwork = \"n\"\n[services]\nfile = \"c/y.yml\"\nproject = \"p\"\n"),
        );
        let located = locate(&lab, None).unwrap();
        assert!(matches!(located.kind, Kind::Environment(_)), "{located:?}");
        assert_eq!(located.compose(None), lab.join("c/y.yml"));
        assert_eq!(located.topology(), lab.join("t/x.yml"));
        assert_eq!(located.project(), Some("p"));
        assert_eq!(located.network(), Some("n"));
    }

    #[test]
    fn a_nobs_toml_beats_a_book_lab_in_a_parent() {
        let scratch = Scratch::new("beats-book");
        let book = scratch.book_lab("book");
        scratch.file("book/inner/nobs.toml", &environment_text());
        let located = locate(&book.join("inner"), None).unwrap();
        assert_eq!(located.dir, book.join("inner"));
        assert!(matches!(located.kind, Kind::Environment(_)), "{located:?}");
    }

    #[test]
    fn the_walk_is_per_kind_so_a_chapter_compose_file_still_finds_the_book_lab() {
        let scratch = Scratch::new("per-kind");
        let book = scratch.book_lab("book");
        let located = locate(&book.join("chapters/ch1"), None).unwrap();
        assert_eq!(located.dir, book);
        assert_eq!(located.kind, Kind::BookLab(None));
    }

    #[test]
    fn a_given_matching_folder_wins_over_the_walk() {
        let scratch = Scratch::new("given");
        scratch.file("ws/nobs.toml", &environment_text());
        let lab = scratch.dir("lab");
        scratch.file("lab/docker-compose.yml", "");
        let located = locate(&scratch.dir("ws/a"), Some(&lab)).unwrap();
        assert_eq!(located.dir, lab);
        assert_eq!(located.kind, Kind::LabcliLab);
    }

    #[test]
    fn a_given_bare_folder_is_an_error_naming_it() {
        let scratch = Scratch::new("given-bare");
        scratch.file("ws/nobs.toml", &environment_text());
        let bare = scratch.dir("ws/bare");
        let error = locate(&bare, Some(&bare)).unwrap_err();
        assert_eq!(error, LocateError::NotAt(bare.clone()));
        assert_eq!(
            error.to_string(),
            format!("no environment at {}", bare.display())
        );
    }

    #[test]
    fn a_bare_folder_tree_finds_nothing() {
        let scratch = Scratch::new("bare");
        let error = locate(&scratch.dir("a/b"), None).unwrap_err();
        assert_eq!(error, LocateError::NotFound);
        assert_eq!(error.to_string(), "no environment found from here");
    }

    #[test]
    fn a_scenario_compose_file_is_under_chapters_for_every_kind() {
        let scratch = Scratch::new("scenario");
        let lab = scratch.dir("lab");
        scratch.file("lab/docker-compose.yml", "");
        let labcli = locate(&lab, None).unwrap();
        assert_eq!(
            labcli.compose(Some("x")),
            lab.join("chapters/x/docker-compose.yml")
        );
        scratch.file(
            "lab/nobs.toml",
            &format!("{FILE_SOT}[services]\nfile = \"c/y.yml\"\n"),
        );
        let overridden = locate(&lab, None).unwrap();
        assert!(
            matches!(overridden.kind, Kind::Environment(_)),
            "{overridden:?}"
        );
        assert_eq!(
            overridden.compose(Some("x")),
            lab.join("chapters/x/docker-compose.yml")
        );
    }

    #[test]
    fn project_is_the_services_project_netobs_for_a_book_lab_and_none_for_a_plain_lab() {
        let scratch = Scratch::new("project");
        let ws = scratch.dir("ws");
        scratch.file("ws/nobs.toml", &environment_text());
        assert_eq!(locate(&ws, None).unwrap().project(), Some("nobs-t-one"));
        scratch.file("plain/nobs.toml", FILE_SOT);
        assert_eq!(
            locate(&scratch.0.join("plain"), None).unwrap().project(),
            None
        );
        let book = scratch.book_lab("book");
        assert_eq!(locate(&book, None).unwrap().project(), Some("netobs"));
        let lab = scratch.dir("lab");
        scratch.file("lab/docker-compose.yml", "");
        assert_eq!(locate(&lab, None).unwrap().project(), None);
    }

    #[test]
    fn an_environment_file_next_to_the_book_layout_makes_a_book_lab_with_overrides() {
        let scratch = Scratch::new("book-overrides");
        let book = scratch.book_lab("book");
        scratch.file(
            "book/nobs.toml",
            &format!("{FILE_SOT}[devices]\ntopology = \"t/x.yml\"\nnetwork = \"n\"\n[services]\nproject = \"p\"\n"),
        );
        let located = locate(&book, None).unwrap();
        assert!(
            matches!(located.kind, Kind::BookLab(Some(_))),
            "{located:?}"
        );
        assert_eq!(located.project(), Some("p"));
        assert_eq!(located.network(), Some("n"));
        assert_eq!(located.topology(), book.join("t/x.yml"));
        assert_eq!(
            located.compose(Some("ch1")),
            book.join("chapters/ch1/docker-compose.yml")
        );
    }

    #[test]
    fn a_book_lab_without_an_environment_file_is_named_netobs_on_network_observability() {
        let scratch = Scratch::new("book-defaults");
        let book = scratch.book_lab("book");
        let located = locate(&book, None).unwrap();
        assert_eq!(located.project(), Some("netobs"));
        assert_eq!(located.network(), Some("network-observability"));
    }

    #[test]
    fn a_lab_has_a_network_only_when_its_environment_file_names_one() {
        let scratch = Scratch::new("network");
        let lab = scratch.dir("lab");
        scratch.file("lab/docker-compose.yml", "");
        assert_eq!(locate(&lab, None).unwrap().network(), None);
        scratch.file("lab/nobs.toml", FILE_SOT);
        assert_eq!(locate(&lab, None).unwrap().network(), None);
        scratch.file(
            "lab/nobs.toml",
            &format!("{FILE_SOT}[devices]\nnetwork = \"n\"\n"),
        );
        assert_eq!(locate(&lab, None).unwrap().network(), Some("n"));
    }

    #[test]
    fn a_bad_nobs_toml_is_an_error_naming_its_path() {
        let scratch = Scratch::new("bad");
        scratch.file("ws/docker-compose.yml", "");
        let file = scratch.file("ws/nobs.toml", &format!("colour = \"red\"\n{FILE_SOT}"));
        let expected = LocateError::Settings {
            path: file.clone(),
            reason: "colour: unknown key".to_string(),
        };
        let error = locate(&scratch.dir("ws/a"), None).unwrap_err();
        assert_eq!(error, expected);
        assert_eq!(
            error.to_string(),
            format!("{}: colour: unknown key", file.display())
        );
        assert_eq!(
            locate(&scratch.0, Some(&scratch.0.join("ws"))),
            Err(expected)
        );
    }

    #[test]
    fn find_environments_from_the_environments_repo_holds_nobs_t_two_once() {
        assert_eq!(
            find_environments(&fixture("environments-repo")),
            [(
                "nobs-t-two".to_string(),
                "Environment two".to_string(),
                fixture("environments-repo/environments/nobs-t-two")
            )]
        );
    }

    #[test]
    fn find_environments_from_inside_env_one_holds_the_located_environment() {
        assert_eq!(
            find_environments(&fixture("env-one/sub")),
            [(
                "nobs-t-one".to_string(),
                "Environment one".to_string(),
                fixture("env-one")
            )]
        );
    }

    #[test]
    fn find_environments_from_a_bare_folder_is_empty() {
        let scratch = Scratch::new("find-bare");
        assert_eq!(find_environments(&scratch.0), []);
    }

    #[test]
    fn the_fixtures_hold_their_blocks_and_names() {
        let text = |relative: &str| fs::read_to_string(fixture(relative)).unwrap();
        let one = text("env-one/nobs.toml");
        assert!(one.contains("backend = \"infrahub\"\n"), "{one}");
        assert!(one.contains("name = \"nobs-t-one\"\n"), "{one}");
        assert!(one.contains("project = \"nobs-t-one\"\n"), "{one}");
        let two = text("environments-repo/environments/nobs-t-two/nobs.toml");
        assert!(two.contains("backend = \"infrahub\"\n"), "{two}");
        assert!(two.contains("name = \"nobs-t-two\"\n"), "{two}");
        assert!(two.contains("project = \"nobs-t-two\"\n"), "{two}");
        let lab = text("labcli-yaml/nobs.toml");
        assert!(lab.contains("backend = \"file\"\n"), "{lab}");
        assert!(lab.contains("project = \"nobs-t-yaml\"\n"), "{lab}");
        for (topology, name) in [
            ("book-lab/containerlab/lab.yml", "nobs-t-book"),
            ("labcli-example/containerlab/lab.clab.yml", "nobs-t-labcli"),
            ("labcli-yaml/containerlab/lab.clab.yaml", "nobs-t-yaml"),
        ] {
            assert!(
                text(topology).starts_with(&format!("name: {name}\n")),
                "{topology}"
            );
        }
    }

    #[test]
    fn nodes_say_what_makes_the_nodes_of_each_kind_of_folder() {
        let scratch = Scratch::new("nodes");
        let book = scratch.book_lab("book");
        scratch.file("ws/nobs.toml", &environment_text());
        scratch.file("ws/containerlab/lab.clab.yml", "");
        scratch.file("ws-bare/nobs.toml", &environment_text());
        scratch.file("ws-project/nobs.toml", &environment_text());
        scratch.file("ws-project/nobs_project.yml", "");
        scratch.file("project/nobs_project.yml", "");
        scratch.file("project-compose/nobs_project.yml", "");
        scratch.file("project-compose/docker-compose.yml", "");
        scratch.file("project-yaml/nobs_project.yml", "");
        scratch.file("project-yaml/containerlab/lab.clab.yaml", "");
        scratch.file("labcli/docker-compose.yml", "");
        scratch.file("labcli/containerlab/lab.clab.yml", "");
        scratch.file("compose/docker-compose.yml", "");
        scratch.file("topology/containerlab/lab.clab.yaml", "");
        for (folder, nodes) in [
            (book, Some(Nodes::Chapters)),
            (scratch.0.join("ws"), Some(Nodes::Topology)),
            (scratch.0.join("ws-bare"), None),
            (scratch.0.join("ws-project"), Some(Nodes::Project)),
            (scratch.0.join("project"), Some(Nodes::Project)),
            (scratch.0.join("project-compose"), Some(Nodes::Project)),
            (scratch.0.join("project-yaml"), Some(Nodes::Project)),
            (scratch.0.join("labcli"), Some(Nodes::Topology)),
            (scratch.0.join("compose"), None),
            (scratch.0.join("topology"), Some(Nodes::Topology)),
        ] {
            let located = locate(&folder, Some(&folder)).unwrap();
            assert_eq!(located.nodes(), nodes, "{folder:?}");
        }
    }

    #[test]
    fn in_a_project_folder_the_topology_is_the_rendered_file_before_a_setting_and_a_yaml() {
        let scratch = Scratch::new("project-topology");
        let lab = scratch.dir("lab");
        scratch.file("lab/nobs_project.yml", "");
        scratch.file("lab/containerlab/lab.clab.yaml", "");
        assert_eq!(
            locate(&lab, None).unwrap().topology(),
            lab.join("containerlab/lab.clab.yml")
        );
        scratch.file(
            "lab/nobs.toml",
            &format!("{FILE_SOT}[devices]\ntopology = \"t/x.yml\"\n"),
        );
        let located = locate(&lab, None).unwrap();
        assert!(matches!(located.kind, Kind::Environment(_)), "{located:?}");
        assert_eq!(located.topology(), lab.join(project::TOPOLOGY));
    }

    #[test]
    fn a_folder_with_only_a_containerlab_file_is_a_labcli_lab_found_from_below() {
        for name in ["lab.clab.yaml", "lab.clab.yml"] {
            let scratch = Scratch::new("topology-only");
            let topology = scratch.file(&format!("lab/containerlab/{name}"), "");
            let located = locate(&scratch.dir("lab/containerlab/sub"), None).unwrap();
            assert_eq!(located.dir, scratch.0.join("lab"), "{name}");
            assert_eq!(located.kind, Kind::LabcliLab, "{name}");
            assert_eq!(located.topology(), topology, "{name}");
        }
    }

    #[test]
    fn a_containerlab_file_changes_no_folder_found_by_the_four_markers_before_it() {
        let scratch = Scratch::new("topology-last");
        scratch.file("ws/nobs.toml", &environment_text());
        scratch.file("settings/nobs.toml", FILE_SOT);
        let book = scratch.book_lab("book");
        scratch.file("project/nobs_project.yml", "");
        scratch.file("compose/docker-compose.yml", "");
        scratch.file("compose/inner/containerlab/lab.clab.yml", "");
        for folder in ["ws", "settings", "book", "project"] {
            scratch.file(&format!("{folder}/containerlab/lab.clab.yml"), "");
        }
        let kind = |folder: &Path| locate(folder, None).unwrap().kind;
        assert!(matches!(kind(&scratch.0.join("ws")), Kind::Environment(_)));
        assert!(matches!(
            kind(&scratch.0.join("settings")),
            Kind::Environment(_)
        ));
        assert_eq!(kind(&book), Kind::BookLab(None));
        let project = locate(&scratch.0.join("project"), None).unwrap();
        assert_eq!(project.nodes(), Some(Nodes::Project));
        let inner = scratch.0.join("compose/inner");
        assert_eq!(locate(&inner, None).unwrap().dir, scratch.0.join("compose"));
    }

    #[test]
    fn every_kind_of_folder_gives_an_environment_with_the_data_file_it_has() {
        let scratch = Scratch::new("derived");
        let book = scratch.book_lab("book");
        scratch.file("project/nobs_project.yml", "");
        scratch.file("project/containerlab/lab_vars.yml", "");
        scratch.file("compose/docker-compose.yml", "");
        scratch.file("compose/containerlab/lab.clab.yml", "");
        scratch.file("compose/containerlab/lab_vars.yml", "");
        scratch.file("topology/containerlab/lab.clab.yaml", "");
        scratch.file("bare/docker-compose.yml", "");
        let file = |path: &str| Backend::File {
            path: PathBuf::from(path),
        };
        for (folder, name, backend) in [
            (book, "book", file(LAB_VARS)),
            (
                scratch.0.join("project"),
                "project",
                file("nobs_project.yml"),
            ),
            (scratch.0.join("compose"), "compose", file(LAB_VARS)),
            (
                scratch.0.join("topology"),
                "topology",
                file("containerlab/lab.clab.yaml"),
            ),
            (scratch.0.join("bare"), "bare", Backend::NoFile),
        ] {
            let environment = locate(&folder, Some(&folder)).unwrap().environment();
            assert_eq!(environment.name, name);
            assert_eq!(environment.title, name);
            assert_eq!(environment.sot.backend, backend, "{name}");
            assert_eq!(environment.devices.reach, crate::environment::Reach::Ssh);
            assert_eq!(environment.workshop, None);
        }
    }

    #[test]
    fn a_nobs_toml_gives_its_own_environment_also_next_to_a_book_layout() {
        let scratch = Scratch::new("written");
        scratch.file("ws/nobs.toml", &environment_text());
        let book = scratch.book_lab("book");
        scratch.file("book/nobs.toml", FILE_SOT);
        for (folder, name, backend) in [
            (scratch.0.join("ws"), "nobs-t-one", "infrahub"),
            (book, "book", "devices.yml"),
        ] {
            let located = locate(&folder, Some(&folder)).unwrap();
            let environment = located.environment();
            assert_eq!(Some(&environment), located.file_environment());
            assert_eq!(environment.name, name);
            assert_eq!(
                environment.devices.reach,
                crate::environment::Reach::Simulated
            );
            match environment.sot.backend {
                Backend::Infrahub { .. } => assert_eq!(backend, "infrahub"),
                Backend::File { path } => assert_eq!(path, PathBuf::from(backend)),
                Backend::NoFile => panic!("{name}"),
            }
        }
    }

    #[test]
    fn find_environments_looks_two_levels_down_and_skips_an_old_and_a_bad_nobs_toml() {
        let scratch = Scratch::new("find-bad");
        scratch.file("old/nobs.toml", &format!("kind = \"lab\"\n{FILE_SOT}"));
        scratch.file("a/b/deep/nobs.toml", &environment_text());
        scratch.file("bad/nobs.toml", "name = \"bad\"\n");
        scratch.file("group/good/nobs.toml", &environment_text());
        scratch.file("plain/nobs.toml", FILE_SOT);
        assert_eq!(
            find_environments(&scratch.0),
            [
                (
                    "nobs-t-one".to_string(),
                    "Environment one".to_string(),
                    scratch.0.join("group/good")
                ),
                (
                    "plain".to_string(),
                    "plain".to_string(),
                    scratch.0.join("plain")
                ),
            ]
        );
    }
}
