use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clap::{Args, CommandFactory, Parser, Subcommand};
use nobs_core::actions::{self, Verdict, Way};
use nobs_core::alertmanager::{Alert, Alertmanager, Silence};
use nobs_core::cascade;
use nobs_core::check;
use nobs_core::compose::{network_args, Compose, NetworkAction};
use nobs_core::containerlab::{env_names, sudo_refused_line, Containerlab};
use nobs_core::count::{counted, noun};
use nobs_core::cycle::{self, decision_record, Group};
use nobs_core::device::{
    self, Credentials, Flap, Flapped, NotBack, Pushed, Terminal, Transport, Turn,
};
use nobs_core::env::{load_env, read_env};
use nobs_core::environment::{
    Allow, Backend, Devices, Environment, Extras, Host, Reach, Sot, System,
};
use nobs_core::evidence::{self, decode_admin, decode_oper, rca_record, value_text, Metrics};
use nobs_core::grafana::Grafana;
use nobs_core::http;
use nobs_core::infrahub::{
    annotation, connect, is_local_address, read_schema, Infrahub, Seed, KINDS,
};
use nobs_core::intended::{self, intended, Failure};
use nobs_core::lab::{self, TopologyNode, WaitError};
use nobs_core::lab_vars;
use nobs_core::layers;
use nobs_core::locate::{
    find_environments, locate, Found, Kind, LocateError, Located, Nodes, FILE,
};
use nobs_core::loki::{self, Loki};
use nobs_core::names::{self, Names};
use nobs_core::nautobot::{Error as NautobotError, Load, Nautobot, Outcome};
use nobs_core::prefect::{FlowRun, Prefect};
use nobs_core::preflight::{preflight, Check, Status};
use nobs_core::project;
use nobs_core::prometheus::Prometheus;
use nobs_core::reset;
use nobs_core::runner::{Output, Runner};
use nobs_core::sonda::{
    build_info, check_runnable, pretty, scenario_rows, Reply, ScenarioRow, Sonda,
};
use nobs_core::sot::{self, Device, FileSource, Maintenance, Session, SourceOfTruth};
use nobs_core::stack::{bootstrap, foreign_containers, Bootstrap};
use nobs_core::status::{self, probe_all, Probe, Service, State, Urls, SERVICES};
use nobs_core::time;
use nobs_core::try_it;
use nobs_core::webhook;
use nobs_ssh::Ssh;
use styled::{Frame, Paint};

mod styled;

const SERVICES_HELP: &str = "Services to act on; all of them when none is given";

const SAVE_HELP: &str = "Also write each configuration nobs fetches, or why the fetch failed, to a file in this folder; the folder must not exist";

const DASH: &str = "—";

const LOKI_SINK: &str = "http://loki:3001";

const PROM_REMOTE_WRITE: &str = "http://prometheus:9090/api/v1/write";

const WEBHOOK_ADDRESS: (&str, &str) = ("WEBHOOK_URL", webhook::DEFAULT_URL);

const ALERTNAME: &str = "BgpSessionNotUp";

const FLOW_RUN_LIMIT: u64 = 100;

const TRIGGER_WINDOW_MINUTES: u64 = 120;

const TRIGGER_TRIES: u32 = 15;

const TRIGGER_SECONDS: i64 = 30;

const TRIGGER_PAUSE: Duration = Duration::from_secs(2);

const AUTO_PAUSE: Duration = Duration::from_secs(2);

const FOUND_WAIT: Duration = Duration::from_secs(2);

const SILENCES_SHOWN: usize = 5;

const GROUPS_SHOWN: usize = 5;

const NAUTOBOT_URL: &str = "http://localhost:8080";

const NAUTOBOT_TOKEN_REQUIRED: &str =
    "NAUTOBOT_SUPERUSER_API_TOKEN is required (set it in .env or pass --nautobot-token)";

const KIND_WAIT: Duration = Duration::from_secs(30);

const PREFLIGHT_DEVICE: &str = "srl1";

const PREFLIGHT_FLAP: cascade::Cycle = cascade::Cycle {
    duration: "30s",
    up: "3s",
    down: "24s",
    delay: "10s",
};

const PREFLIGHT_OUT_DIR: &str = "/tmp/preflight-out";

const GRAFANA_LOGIN: &str = "admin";

const WEDGE_PAUSE: Duration = Duration::from_secs(5);

const SRL1_DIRECT: &str = r#"{device="srl1", pipeline="direct"}"#;

const HOSTS: [&str; 5] = [
    "ghcr.io",
    "registry-1.docker.io",
    "github.com",
    "registry.opsmill.io",
    "grafana.com",
];

#[derive(Debug, Parser)]
#[command(
    name = "nobs",
    version,
    about = "Plain nobs opens the screen on the environment found from here, or a list of environments to choose from; without a terminal it prints this help and exits with 2. The commands below run one step without the screen"
)]
pub struct Cli {
    #[arg(
        short,
        long,
        global = true,
        display_order = 100,
        value_name = "PATH",
        help = "Environment folder to use instead of the one nobs finds; NOBS_ENVIRONMENT sets it too"
    )]
    pub environment: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        display_order = 101,
        help = "Run a write without asking, when nobs.toml lets it run after a yes"
    )]
    pub yes: bool,
    #[arg(
        long,
        global = true,
        display_order = 102,
        overrides_with = "no_verbose",
        help = "Print more: the settings nobs changed, the whole build log, and, in nobs docker commands, the detail of Docker Compose"
    )]
    pub verbose: bool,
    #[arg(
        long,
        global = true,
        display_order = 103,
        overrides_with = "verbose",
        help = "Print as usual; this is the default"
    )]
    pub no_verbose: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

static VERBOSE: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Subcommand)]
pub enum Command {
    #[command(about = "Run the services of an environment with Docker Compose")]
    Docker {
        #[command(subcommand)]
        command: DockerCommand,
    },
    #[command(about = "Run the containerlab topology of an environment")]
    Containerlab {
        #[command(subcommand)]
        command: ContainerlabCommand,
    },
    #[command(about = "Bring the book lab up and down, and list what runs")]
    Lab {
        #[command(subcommand)]
        command: LabCommand,
    },
    #[command(about = "Load the nodes of an environment into Nautobot, or delete them from there")]
    Utils {
        #[command(subcommand)]
        command: UtilsCommand,
    },
    #[command(
        about = "Write the containerlab files of an environment from nobs_project.yml, and deploy them"
    )]
    Project {
        #[command(flatten)]
        flags: ProjectFlags,
        #[command(subcommand)]
        command: ProjectCommand,
    },
    #[command(
        about = "Commands for the devices of an environment: fetch, run, shell, render, push, flap and check"
    )]
    Device {
        #[command(subcommand)]
        command: DeviceCommand,
    },
    #[command(about = "Talk to a running sonda-server over HTTP")]
    Sonda {
        #[command(flatten)]
        flags: SondaFlags,
        #[command(subcommand)]
        command: SondaCommand,
    },
    #[command(
        about = "Open the screen on the environment found from here, or a list of environments to choose from; its row sonda only lists the scenarios of a running sonda-server",
        mut_arg("server", |arg| arg.help("Address of Sonda for every environment; nobs looks at --server, then SONDA_SERVER_URL, then the .env file of the environment, then http://localhost:8085 (http://localhost:8080 for sonda only)")),
        mut_arg("api_key", |arg|arg.help("Key to send to Sonda with each call except health and ready; nobs looks at --api-key, then SONDA_API_KEY, then the .env file of the environment"))
    )]
    Tui {
        #[command(flatten)]
        flags: SondaFlags,
    },
    #[command(flatten)]
    Plain(PlainCommand),
    #[command(
        about = "Fill the source of truth of the environment: load the data, or apply a schema"
    )]
    Sot {
        #[command(subcommand)]
        command: SotCommand,
    },
    #[command(
        about = "The workshop's own commands: rca, evidence, cycle, page, try-it, reset and preflight"
    )]
    Workshop {
        #[command(subcommand)]
        command: ExtraCommand,
    },
    #[command(about = "The environments nobs can find")]
    Environment {
        #[command(subcommand)]
        command: EnvironmentCommand,
    },
    #[command(
        about = "Check this machine, then create the .env file of this environment or of the one named with -e"
    )]
    Setup,
    #[command(about = "Check that this machine can run an environment")]
    Preflight,
    #[command(about = "The actions nobs knows, and whether each can run here")]
    Action {
        #[command(subcommand)]
        command: ActionCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum ActionCommand {
    #[command(
        about = "List every action, its kind, what it acts on, its ways and whether it can run here"
    )]
    List,
    #[command(about = "Run one action by its name, with the arguments of its command")]
    Run {
        #[arg(help = "Name of the action, as nobs action list shows it")]
        name: String,
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            help = "Arguments and options of the action's command"
        )]
        rest: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum EnvironmentCommand {
    #[command(about = "List the environments nobs can find")]
    List,
    #[command(about = "Print the blocks of this environment and what nobs does with each")]
    Show,
}

#[derive(Debug, Subcommand)]
pub enum PlainCommand {
    #[command(about = "Start the environment in the background and print its addresses")]
    Up {
        #[arg(
            long,
            overrides_with = "no_build",
            help = "Rebuild the images built from the environment's files before starting"
        )]
        build: bool,
        #[arg(
            long,
            overrides_with = "build",
            help = "Start without rebuilding the images; this is the default"
        )]
        no_build: bool,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Stop the environment and remove its containers; the volumes stay")]
    Down,
    #[command(about = "Stop the environment and remove its containers and its volumes")]
    Destroy,
    #[command(
        about = "Restart the services; with none given, take the environment down and up again with a rebuild"
    )]
    Restart {
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "List the containers of the environment, stopped ones included")]
    Ps {
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(
        about = "Show the logs of one service, or of all of them, and keep following them until Ctrl-C; with --no-follow, print them and stop"
    )]
    Logs {
        #[arg(help = "Service to show; all of them when none is given")]
        service: Option<String>,
        #[arg(
            long,
            value_name = "N",
            default_value_t = 200,
            help = "Show only the last N lines of each service"
        )]
        tail: u32,
        #[arg(
            short,
            long,
            overrides_with = "no_follow",
            help = "Keep showing new lines as they arrive; this is on by default"
        )]
        follow: bool,
        #[arg(
            long,
            overrides_with = "follow",
            help = "Show the lines there are and stop; follow is on by default"
        )]
        no_follow: bool,
    },
    #[command(about = "Run a command inside a running service")]
    Exec {
        #[arg(help = "Service to run the command in")]
        service: String,
        #[arg(
            default_value = "sh",
            help = "Command to run; put words that start with a dash after --"
        )]
        command: Vec<OsString>,
    },
    #[command(about = "Build the images of the services, then start them")]
    Build {
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Ask each of the seven services if it is up, and print one table")]
    Status {
        #[command(flatten)]
        flags: StatusFlags,
    },
    #[command(about = "List the active alerts as one table")]
    Alerts {
        #[command(flatten)]
        flags: AlertsFlags,
    },
    #[command(about = "List the silences as one table")]
    Silences {
        #[command(flatten)]
        flags: SilencesFlags,
    },
    #[command(about = "Print the devices of the environment's source of truth")]
    Devices {
        #[command(flatten)]
        flags: DevicesFlags,
    },
    #[command(about = "Set or clear the maintenance flag of a device in the source of truth")]
    Maintenance {
        #[command(flatten)]
        flags: MaintenanceFlags,
    },
    #[command(
        about = "Flap an interface in Sonda, and the BGP sessions of its healthy peers with it"
    )]
    FlapInterface {
        #[command(flatten)]
        flags: FlapInterfaceFlags,
    },
    #[command(
        about = "Start a link-failover incident in Sonda: a link flaps and its backup link fills up"
    )]
    Incident {
        #[command(flatten)]
        flags: IncidentFlags,
    },
    #[command(about = "List the scenarios registered with sonda-server as a table")]
    Scenarios {
        #[command(flatten)]
        flags: ScenariosFlags,
    },
}

#[derive(Debug, Subcommand)]
pub enum SotCommand {
    #[command(
        about = "Apply the schema to the source of truth, then load the lab variables into it"
    )]
    Load {
        #[command(flatten)]
        flags: LoadInfrahubFlags,
    },
    #[command(about = "Apply a schema file to the source of truth")]
    Schema {
        #[command(flatten)]
        schema: SchemaArgs,
    },
}

#[derive(Debug, Subcommand)]
pub enum ExtraCommand {
    #[command(
        about = "Print the most recent root-cause analyses written by the AI, from the logs"
    )]
    Rca {
        #[command(flatten)]
        flags: RcaFlags,
    },
    #[command(
        about = "For one device and peer, print what the source of truth says, the BGP metrics now, the recent log lines and a hint on the policy"
    )]
    Evidence {
        #[command(flatten)]
        flags: EvidenceFlags,
    },
    #[command(
        about = "Print every step of the workflow for one device and peer; with --trigger, send a new alert first"
    )]
    Cycle {
        #[command(flatten)]
        flags: CycleFlags,
    },
    #[command(about = "Print a sample on-call page made from a firing alert")]
    Page {
        #[command(flatten)]
        flags: PageFlags,
    },
    #[command(about = "Run the four example alert paths one at a time and check each in the logs")]
    TryIt {
        #[command(flatten)]
        flags: TryItFlags,
    },
    #[command(about = "Return the environment to the workshop's known good state")]
    Reset {
        #[command(flatten)]
        flags: ResetFlags,
    },
    #[command(
        about = "Check the running environment for the workshop: the data check waits for the metrics and logs, the dashboard check runs the query of each panel"
    )]
    Preflight {
        #[command(flatten)]
        flags: PreflightFlags,
    },
}

#[derive(Debug, Args)]
pub struct FlapInterfaceFlags {
    #[arg(
        short,
        long,
        value_name = "DEVICE",
        default_value = "srl1",
        help = "Device name (e.g. srl1)"
    )]
    device: String,
    #[arg(
        short,
        long,
        value_name = "INTERFACE",
        default_value = "ethernet-1/1",
        help = "Interface name (e.g. ethernet-1/1)"
    )]
    interface: String,
    #[arg(
        long,
        value_name = "DURATION",
        default_value = cascade::FLAP_DURATION,
        help = "How long the flap runs, as a Sonda duration such as 4m"
    )]
    duration: String,
    #[arg(
        long,
        value_name = "DURATION",
        default_value = cascade::FLAP_UP,
        help = "How long the interface stays up before each down phase, as a Sonda duration"
    )]
    up_duration: String,
    #[arg(
        long,
        value_name = "DURATION",
        default_value = cascade::FLAP_DOWN,
        help = "Time the interface stays down in each cycle; the default is long enough for the alert BgpSessionNotUp to fire"
    )]
    down_duration: String,
    #[arg(
        long,
        value_name = "DURATION",
        default_value = "10s",
        help = "Wait between the interface going down and BGP going down"
    )]
    cascade_delay: String,
    #[arg(
        long,
        help = "Flap the interface only and leave BGP up, to fire the alert PeerInterfaceFlapping alone"
    )]
    no_cascade: bool,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of Sonda; nobs looks at --sonda-url, then SONDA_SERVER_URL, then http://localhost:8085"
    )]
    sonda_url: Option<String>,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of the logs service that Sonda writes the UPDOWN log lines to; nobs looks at --loki-url, then SONDA_LOKI_SINK_URL, then http://loki:3001"
    )]
    loki_url: Option<String>,
    #[arg(
        long,
        value_name = "KEY",
        help = "Key for sonda-server; nobs looks at --sonda-api-key, then SONDA_API_KEY"
    )]
    sonda_api_key: Option<String>,
    #[arg(long, help = "Wait until each flap scenario is finished or stopped")]
    follow: bool,
}

#[derive(Debug, Args)]
pub struct IncidentFlags {
    #[arg(
        short,
        long,
        value_name = "DEVICE",
        default_value = "srl1",
        help = "Device that all the incident's data is about"
    )]
    device: String,
    #[arg(
        long,
        value_name = "INTERFACE",
        default_value = "ethernet-1/10",
        help = "Interface that flaps first"
    )]
    primary_interface: String,
    #[arg(
        long,
        value_name = "INTERFACE",
        default_value = "ethernet-1/1",
        help = "Interface that takes the load while the primary is down"
    )]
    backup_interface: String,
    #[arg(
        short,
        long,
        value_name = "KIND",
        default_value = INCIDENT_KIND,
        help = format!("Kind of incident; {INCIDENT_KIND} is the only one")
    )]
    kind: String,
    #[arg(
        long,
        value_name = "DURATION",
        default_value = "3m",
        help = "How long the incident runs, such as 2m, 5m or 30s; a bare number is seconds"
    )]
    duration: String,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of Sonda; nobs looks at --sonda-url, then SONDA_SERVER_URL, then http://localhost:8085"
    )]
    sonda_url: Option<String>,
    #[arg(
        long,
        value_name = "URL",
        help = "Address that Sonda sends the metrics to by Prometheus remote write; nobs looks at --prom-url, then SONDA_PROM_REMOTE_WRITE_URL, then http://prometheus:9090/api/v1/write"
    )]
    prom_url: Option<String>,
    #[arg(
        long,
        value_name = "KEY",
        help = "Key for sonda-server; nobs looks at --sonda-api-key, then SONDA_API_KEY"
    )]
    sonda_api_key: Option<String>,
    #[arg(long, help = "Wait until the scenarios are finished")]
    follow: bool,
}

#[derive(Debug, Args)]
pub struct ScenariosFlags {
    #[arg(
        long,
        value_name = "URL",
        help = "Address of Sonda; nobs looks at --sonda-url, then SONDA_SERVER_URL, then http://localhost:8085"
    )]
    sonda_url: Option<String>,
}

#[derive(Debug, Args)]
pub struct MetricsUrl {
    #[arg(
        id = "metrics-url",
        long = "metrics-url",
        value_name = "URL",
        help = "Address of the metrics service; nobs looks at --metrics-url, then METRICS_URL, then http://localhost:9090 (old names, still work: --prom-url, PROMETHEUS_URL)"
    )]
    new: Option<String>,
    #[arg(id = "prom-url", long = "prom-url", value_name = "URL", hide = true)]
    old: Option<String>,
}

type Place<'a> = &'a dyn Fn(&str) -> Option<String>;

impl MetricsUrl {
    fn flags(&self) -> [Option<&str>; 2] {
        [self.new.as_deref(), self.old.as_deref()]
    }

    fn address(&self, places: &[Place<'_>]) -> String {
        status::address(Service::Metrics, &self.flags(), places)
    }
}

#[derive(Debug, Args)]
pub struct LogsUrl {
    #[arg(
        id = "logs-url",
        long = "logs-url",
        value_name = "URL",
        help = "Address of the logs service; nobs looks at --logs-url, then LOGS_URL, then http://localhost:3001 (old names, still work: --loki-url, LOKI_URL)"
    )]
    new: Option<String>,
    #[arg(id = "loki-url", long = "loki-url", value_name = "URL", hide = true)]
    old: Option<String>,
}

impl LogsUrl {
    fn flags(&self) -> [Option<&str>; 2] {
        [self.new.as_deref(), self.old.as_deref()]
    }

    fn address(&self, places: &[Place<'_>]) -> String {
        status::address(Service::Logs, &self.flags(), places)
    }
}

#[derive(Debug, Args)]
pub struct AlertsUrl {
    #[arg(
        id = "alerts-url",
        long = "alerts-url",
        value_name = "URL",
        help = "Address of the alerts service; nobs looks at --alerts-url, then ALERTS_URL, then http://localhost:9093 (old names, still work: --am-url, --alertmanager-url, ALERTMANAGER_URL)"
    )]
    new: Option<String>,
    #[arg(id = "am-url", long = "am-url", value_name = "URL", hide = true)]
    old: Option<String>,
    #[arg(
        id = "alertmanager-url",
        long = "alertmanager-url",
        value_name = "URL",
        hide = true
    )]
    older: Option<String>,
}

impl AlertsUrl {
    fn flags(&self) -> [Option<&str>; 3] {
        [
            self.new.as_deref(),
            self.old.as_deref(),
            self.older.as_deref(),
        ]
    }

    fn address(&self, places: &[Place<'_>]) -> String {
        status::address(Service::Alerts, &self.flags(), places)
    }
}

#[derive(Debug, Args)]
pub struct SotUrl {
    #[arg(
        id = "sot-url",
        long = "sot-url",
        value_name = "URL",
        help = "Address of the source of truth; nobs looks at --sot-url, then INFRAHUB_ADDRESS, then http://localhost:8000 (old names, still work: --infrahub-url, --address)"
    )]
    new: Option<String>,
    #[arg(
        id = "infrahub-url",
        long = "infrahub-url",
        value_name = "URL",
        hide = true
    )]
    old: Option<String>,
    #[arg(id = "address", long = "address", value_name = "URL", hide = true)]
    older: Option<String>,
}

impl SotUrl {
    fn flags(&self) -> [Option<&str>; 3] {
        [
            self.new.as_deref(),
            self.old.as_deref(),
            self.older.as_deref(),
        ]
    }

    fn given(&self) -> Option<String> {
        status::given(Service::Sot, &self.flags(), &[])
    }

    fn address(&self, places: &[Place<'_>]) -> String {
        status::address(Service::Sot, &self.flags(), places)
    }
}

#[derive(Debug, Args)]
pub struct FlowsUrl {
    #[arg(
        id = "flows-url",
        long = "flows-url",
        value_name = "URL",
        help = "Address of the flows service; nobs looks at --flows-url, then PREFECT_API_URL, then http://localhost:4200 (old name, still works: --prefect-url)"
    )]
    new: Option<String>,
    #[arg(
        id = "prefect-url",
        long = "prefect-url",
        value_name = "URL",
        hide = true
    )]
    old: Option<String>,
}

impl FlowsUrl {
    fn flags(&self) -> [Option<&str>; 2] {
        [self.new.as_deref(), self.old.as_deref()]
    }

    fn address(&self, places: &[Place<'_>]) -> String {
        status::address(Service::Flows, &self.flags(), places)
    }
}

#[derive(Debug, Args)]
pub struct ResetFlags {
    #[command(flatten)]
    alerts: AlertsUrl,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of Sonda; nobs looks at --sonda-url, then SONDA_SERVER_URL, then http://localhost:8085"
    )]
    sonda_url: Option<String>,
    #[command(flatten)]
    logs: LogsUrl,
    #[command(flatten)]
    sot: SotUrl,
    #[arg(
        long,
        help = "Do not restart sonda-logs, even when its sending of log lines seems stuck"
    )]
    skip_sonda_logs: bool,
    #[arg(
        long,
        value_name = "TOKEN",
        help = "Token for the source of truth; nobs looks at --token, then INFRAHUB_API_TOKEN"
    )]
    token: Option<String>,
    #[arg(
        long,
        help = "Load even when the source of truth is not a local address"
    )]
    remote: bool,
}

#[derive(Debug, Args)]
pub struct PreflightFlags {
    #[arg(
        long,
        help = "Accepted so old command lines still work; the screenshot check is not built in nobs, so this changes nothing"
    )]
    skip_c: bool,
    #[arg(
        long,
        value_name = "DIR",
        help = "Where to write the data check to layer_a.json, the dashboard check to layer_b.json, and REPORT.md; nobs looks at --out-dir, then PREFLIGHT_OUT_DIR, then /tmp/preflight-out"
    )]
    out_dir: Option<PathBuf>,
    #[command(flatten)]
    metrics: MetricsUrl,
    #[command(flatten)]
    logs: LogsUrl,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of Grafana; nobs looks at --grafana-url, then GRAFANA_URL, then http://localhost:3000"
    )]
    grafana_url: Option<String>,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of Sonda; nobs looks at --sonda-url, then SONDA_SERVER_URL, then http://localhost:8085"
    )]
    sonda_url: Option<String>,
    #[command(flatten)]
    sot: SotUrl,
    #[arg(
        long,
        value_name = "TOKEN",
        help = "Token for the source of truth; nobs looks at --token, then INFRAHUB_API_TOKEN"
    )]
    token: Option<String>,
}

#[derive(Debug, Args)]
pub struct TryItFlags {
    #[arg(long, help = "Do not wait for a key between the steps")]
    auto: bool,
    #[arg(
        long,
        value_name = "SECONDS",
        default_value_t = 60,
        help = "How many seconds to wait for the log line of each path"
    )]
    timeout: u64,
    #[command(flatten)]
    metrics: MetricsUrl,
    #[command(flatten)]
    logs: LogsUrl,
    #[command(flatten)]
    alerts: AlertsUrl,
    #[command(flatten)]
    sot: SotUrl,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of the webhook; nobs looks at --webhook-url, then WEBHOOK_URL, then http://localhost:9997/v1/api/webhook"
    )]
    webhook_url: Option<String>,
    #[arg(
        long,
        value_name = "TOKEN",
        help = "Token for the source of truth; nobs looks at --token, then INFRAHUB_API_TOKEN"
    )]
    token: Option<String>,
}

#[derive(Debug, Args)]
pub struct CycleFlags {
    #[arg(help = "Device name (e.g. srl1).")]
    device: String,
    #[arg(help = "Peer IP (e.g. 10.1.99.2).")]
    peer: String,
    #[arg(long, help = "Send a new alert through the webhook first")]
    trigger: bool,
    #[arg(
        long,
        value_name = "STATUS",
        default_value = "firing",
        value_parser = ["firing", "resolved"],
        hide_default_value = true,
        help = "Alert status to post with --trigger: 'firing' (default) or 'resolved'."
    )]
    status: String,
    #[arg(
        long,
        value_name = "N",
        default_value_t = 30,
        help = "How many minutes back to look for the recent lines"
    )]
    minutes: u64,
    #[command(flatten)]
    alerts: AlertsUrl,
    #[command(flatten)]
    logs: LogsUrl,
    #[command(flatten)]
    flows: FlowsUrl,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of the webhook; nobs looks at --webhook-url, then WEBHOOK_URL, then http://localhost:9997/v1/api/webhook"
    )]
    webhook_url: Option<String>,
}

#[derive(Debug, Args)]
pub struct PageFlags {
    #[arg(
        short,
        long,
        value_name = "ALERT",
        default_value = ALERTNAME,
        hide_default_value = true,
        help = "Alertname to filter by; the default is BgpSessionNotUp"
    )]
    alert: String,
    #[arg(
        short,
        long,
        value_name = "DEVICE",
        default_value = "",
        hide_default_value = true,
        help = "Show only alerts on this device"
    )]
    device: String,
    #[arg(
        short,
        long,
        value_name = "PEER",
        default_value = "",
        hide_default_value = true,
        help = "Show only alerts on this peer address"
    )]
    peer: String,
    #[arg(
        long,
        value_name = "HH:MM",
        help = "Time to print on the page, as HH:MM; the current time in UTC when none is given"
    )]
    now: Option<String>,
    #[command(flatten)]
    alerts: AlertsUrl,
}

#[derive(Debug, Args)]
pub struct RcaFlags {
    #[arg(help = "Device name (e.g. srl1). Optional — defaults to any device.")]
    device: Option<String>,
    #[arg(help = "Peer IP (e.g. 10.1.99.2). Optional — defaults to any peer.")]
    peer: Option<String>,
    #[arg(
        long,
        value_name = "N",
        default_value_t = 1,
        help = "Number of most-recent records to show."
    )]
    last: u64,
    #[arg(
        long,
        value_name = "N",
        default_value_t = 60,
        help = "How far back to look."
    )]
    minutes: u64,
    #[command(flatten)]
    logs: LogsUrl,
}

#[derive(Debug, Args)]
pub struct EvidenceFlags {
    #[arg(help = "Device name (e.g. srl1).")]
    device: String,
    #[arg(help = "Peer IP address (e.g. 10.1.99.2).")]
    peer: String,
    #[arg(
        long,
        value_name = "NAME",
        default_value = "ipv4-unicast",
        help = "Address family of the BGP session"
    )]
    afi_safi: String,
    #[arg(
        long,
        value_name = "NAME",
        default_value = "default",
        help = "Name of the network instance of the BGP session"
    )]
    instance: String,
    #[arg(
        long,
        value_name = "N",
        default_value_t = 10,
        help = "How many minutes back to look for log lines"
    )]
    log_minutes: u64,
    #[arg(
        long,
        value_name = "N",
        default_value_t = 20,
        help = "How many log lines to show at most"
    )]
    log_limit: u64,
    #[command(flatten)]
    metrics: MetricsUrl,
    #[command(flatten)]
    logs: LogsUrl,
    #[command(flatten)]
    sot: SotUrl,
    #[arg(
        long,
        value_name = "TOKEN",
        help = "Token for the source of truth; nobs looks at --token, then INFRAHUB_API_TOKEN"
    )]
    token: Option<String>,
}

#[derive(Debug, Args)]
pub struct InfrahubFlags {
    #[command(flatten)]
    sot: SotUrl,
    #[arg(
        long,
        value_name = "TOKEN",
        help = "Token for the source of truth; nobs looks at --token, then INFRAHUB_API_TOKEN"
    )]
    token: Option<String>,
}

#[derive(Debug, Args)]
pub struct NautobotFlags {
    #[arg(
        long,
        value_name = "URL",
        help = "Address of Nautobot; nobs looks at --nautobot-url, then NAUTOBOT_URL, then http://localhost:8080"
    )]
    nautobot_url: Option<String>,
    #[arg(
        long,
        value_name = "TOKEN",
        help = "Token for Nautobot; nobs looks at --nautobot-token, then NAUTOBOT_SUPERUSER_API_TOKEN"
    )]
    nautobot_token: Option<String>,
}

#[derive(Debug, Args)]
pub struct LoadInfrahubFlags {
    #[arg(
        long,
        value_name = "PATH",
        help = "Schema file; the schema key of the [sot] block of nobs.toml when none is given; a relative path is taken from the environment folder"
    )]
    schema: Option<PathBuf>,
    #[arg(
        long,
        value_name = "PATH",
        help = "Lab variables file; the load_from key of the [sot] block of nobs.toml, else lab_vars.yml, when none is given; a relative path is taken from the environment folder"
    )]
    lab_vars: Option<PathBuf>,
    #[arg(long, help = "Do not apply the schema; only load the lab variables")]
    skip_schema: bool,
    #[arg(
        long,
        help = "Load even when the source of truth is not a local address"
    )]
    remote: bool,
    #[command(flatten)]
    infrahub: InfrahubFlags,
}

#[derive(Debug, Args)]
pub struct MaintenanceFlags {
    #[arg(
        short,
        long,
        value_name = "NAME",
        help = "Name of the device in the source of truth"
    )]
    device: String,
    #[arg(
        long,
        overrides_with = "clear",
        help = "Set the maintenance flag to true; this is the default"
    )]
    state: bool,
    #[arg(
        long,
        overrides_with = "state",
        help = "Set the maintenance flag to false"
    )]
    clear: bool,
    #[arg(
        long,
        value_name = "KIND",
        default_value = "WorkshopDevice",
        help = "Kind of the source-of-truth object to update"
    )]
    kind: String,
    #[command(flatten)]
    infrahub: InfrahubFlags,
}

#[derive(Debug, Args)]
pub struct DevicesFlags {
    #[command(flatten)]
    sot: SotUrl,
    #[arg(
        long,
        value_name = "TOKEN",
        help = "Token for the source of truth; nobs looks at --token, then INFRAHUB_API_TOKEN"
    )]
    token: Option<String>,
}

#[derive(Debug, Args)]
pub struct SchemaArgs {
    #[arg(
        help = "Schema file; the schema key of the [sot] block of nobs.toml when none is given; a relative path is taken from the environment folder"
    )]
    path: Option<PathBuf>,
    #[arg(
        long,
        help = "Load even when the source of truth is not a local address"
    )]
    remote: bool,
    #[command(flatten)]
    infrahub: InfrahubFlags,
}

#[derive(Debug, Args)]
pub struct AlertsFlags {
    #[command(flatten)]
    alerts: AlertsUrl,
    #[arg(
        short,
        long,
        value_name = "KEY=VALUE",
        help = "Show only alerts that have this label; repeat it for more labels, and an alert must have them all"
    )]
    label: Vec<String>,
    #[arg(
        long,
        overrides_with = "no_silenced",
        help = "Show silenced alerts; this is on by default"
    )]
    silenced: bool,
    #[arg(
        long,
        overrides_with = "silenced",
        help = "Leave out silenced alerts; they are shown by default"
    )]
    no_silenced: bool,
    #[arg(
        long,
        overrides_with = "no_inhibited",
        help = "Show inhibited alerts; this is on by default"
    )]
    inhibited: bool,
    #[arg(
        long,
        overrides_with = "inhibited",
        help = "Leave out inhibited alerts; they are shown by default"
    )]
    no_inhibited: bool,
}

#[derive(Debug, Args)]
pub struct SilencesFlags {
    #[command(flatten)]
    alerts: AlertsUrl,
    #[arg(long, help = "Show expired silences too")]
    show_expired: bool,
}

#[derive(Debug, Args)]
pub struct StatusFlags {
    #[command(flatten)]
    metrics: MetricsUrl,
    #[command(flatten)]
    logs: LogsUrl,
    #[command(flatten)]
    alerts: AlertsUrl,
    #[command(flatten)]
    sot: SotUrl,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of Grafana; nobs looks at --grafana-url, then http://localhost:3000"
    )]
    grafana_url: Option<String>,
    #[command(flatten)]
    flows: FlowsUrl,
    #[arg(
        long,
        value_name = "URL",
        help = "Address of Sonda; nobs looks at --sonda-url, then SONDA_SERVER_URL, then http://localhost:8085"
    )]
    sonda_url: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct SondaFlags {
    #[arg(
        long,
        global = true,
        value_name = "URL",
        help = "Address of the server; nobs looks at --server, then SONDA_SERVER_URL, then the .env file of the current folder, then http://localhost:8080"
    )]
    server: Option<String>,
    #[arg(
        long,
        global = true,
        value_name = "KEY",
        help = "Key to send with each call except health and ready; nobs looks at --api-key, then SONDA_API_KEY, then the .env file of the current folder"
    )]
    api_key: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum SondaCommand {
    #[command(about = "Check that the server is alive")]
    Health,
    #[command(about = "Check that the server is ready")]
    Ready,
    #[command(about = "List the scenarios as a table")]
    List,
    #[command(about = "Print one scenario")]
    Show {
        #[arg(help = "Id of the scenario")]
        id: String,
    },
    #[command(about = "Print the numbers of one scenario")]
    Stats {
        #[arg(help = "Id of the scenario")]
        id: String,
    },
    #[command(about = "Stop and remove one scenario")]
    Delete {
        #[arg(help = "Id of the scenario")]
        id: String,
    },
    #[command(about = "Send a scenario file to the server to run it")]
    Load {
        #[arg(help = "Scenario file; it must have kind: runnable at the start of a line")]
        file: PathBuf,
    },
    #[command(about = "Send one event file to the server")]
    Event {
        #[arg(help = "File with the event as JSON")]
        file: PathBuf,
    },
    #[command(about = "Print the metrics of the server")]
    Metrics,
    #[command(about = "Print the version of the server")]
    Version,
}

#[derive(Debug, Subcommand)]
pub enum DeviceCommand {
    #[command(about = "Print the running configuration of a device, one set line per setting")]
    Fetch {
        #[arg(help = "Node name in the environment's topology file")]
        name: String,
    },
    #[command(about = "Run one command on a device and print its answer")]
    Run {
        #[arg(help = "Node name in the environment's topology file")]
        name: String,
        #[arg(help = "The command, as one quoted text")]
        command: String,
    },
    #[command(about = "Open a shell on a device in this terminal, until the shell ends")]
    Shell {
        #[arg(help = "Node name in the environment's topology file")]
        name: String,
    },
    #[command(
        about = "Print the intended configuration of a device, from the environment's template"
    )]
    Render {
        #[arg(help = "Node name in the environment's topology file")]
        name: String,
    },
    #[command(
        about = "Send the intended configuration to a device in one commit, after a yes, and fetch it again"
    )]
    Push {
        #[arg(help = "Node name in the environment's topology file")]
        name: String,
        #[arg(long, value_name = "FOLDER", help = SAVE_HELP)]
        save: Option<PathBuf>,
    },
    #[command(
        about = "Fetch every device in turn and say which ones lack intended lines; ends with 1 when a device differs or fails"
    )]
    Check {
        #[arg(long, value_name = "FOLDER", help = SAVE_HELP)]
        save: Option<PathBuf>,
    },
    #[command(
        about = "Take one interface of a device down after a yes; the device brings it back by itself after the delay"
    )]
    Flap {
        #[arg(help = "Node name in the environment's topology file")]
        name: String,
        #[arg(help = "The device's own name of the interface, such as ethernet-1/1")]
        interface: String,
        #[arg(
            long,
            value_name = "SECONDS",
            default_value_t = device::FLAP_DELAY,
            help = format!(
                "The time the interface stays down, and up before the next flap; {}",
                device::delay_limits()
            )
        )]
        delay: u64,
        #[arg(
            long,
            value_name = "N",
            default_value_t = device::FLAP_COUNT,
            help = format!(
                "How many times to flap the interface; {}",
                device::count_limits()
            )
        )]
        count: u32,
    },
}

#[derive(Debug, Args)]
pub struct ContainerlabFlags {
    #[arg(
        help = "Topology file; the one under containerlab/ in the environment folder when none is given"
    )]
    topology: Option<PathBuf>,
    #[arg(
        long,
        overrides_with = "no_sudo",
        help = "Run containerlab with sudo; this is on by default"
    )]
    sudo: bool,
    #[arg(
        long,
        overrides_with = "sudo",
        help = "Run containerlab without sudo; sudo is on by default"
    )]
    no_sudo: bool,
    #[arg(long, help = SUDO_NO_PROMPT_HELP)]
    sudo_no_prompt: bool,
}

#[derive(Debug, Subcommand)]
pub enum ContainerlabCommand {
    #[command(about = "Create the lab from the topology file and start its nodes")]
    Deploy {
        #[command(flatten)]
        flags: ContainerlabFlags,
    },
    #[command(about = "Stop and remove the lab of the topology file")]
    Destroy {
        #[command(flatten)]
        flags: ContainerlabFlags,
    },
    #[command(about = "List the nodes of the lab of the topology file")]
    Inspect {
        #[command(flatten)]
        flags: ContainerlabFlags,
    },
}

#[derive(Debug, Args)]
pub struct ProjectFlags {
    #[arg(
        long,
        value_name = "PATH",
        help = "Project file to read (default: nobs_project.yml in the environment folder); a relative path starts at the environment folder"
    )]
    project: Option<PathBuf>,
    #[arg(
        long,
        overrides_with = "no_sudo",
        help = "Run containerlab with sudo for deploy; this is on by default"
    )]
    sudo: bool,
    #[arg(
        long,
        overrides_with = "sudo",
        help = "Run containerlab without sudo for deploy; sudo is on by default"
    )]
    no_sudo: bool,
}

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    #[command(
        about = "Write the topology, lab_vars.yml and one startup configuration per node under containerlab/"
    )]
    Render {
        #[arg(
            long,
            help = "Write nothing; list each file that is missing or different, and exit 1 if there is one"
        )]
        check: bool,
    },
    #[command(
        about = "Write the files as render does, then deploy the topology with containerlab"
    )]
    Deploy {
        #[arg(long, help = SUDO_NO_PROMPT_HELP)]
        sudo_no_prompt: bool,
    },
}

const SUDO_NO_PROMPT_HELP: &str = "Fail instead of asking for a password when sudo needs one";

const LAB_TOPOLOGY_HELP: &str = "Topology file, a relative path starts at the environment folder; the topology setting of nobs.toml, else containerlab/lab.yml in the environment folder, when none is given";

const LAB_SCENARIO_HELP: &str =
    "Scenario to use, a folder of chapters/ in the lab folder; LAB_SCENARIO when none is given";

const LAB_SUDO_HELP: &str = "Run containerlab with sudo; off by default, LAB_SUDO sets it too";

const LAB_NO_SUDO_HELP: &str = "Run containerlab without sudo; this is the default";

const LAB_SUDO_NO_PROMPT_HELP: &str =
    "When sudo is on (--sudo or LAB_SUDO), fail instead of asking for a password";

#[derive(Debug, Args)]
pub struct SudoFlags {
    #[arg(long, overrides_with = "no_sudo", help = LAB_SUDO_HELP)]
    sudo: bool,
    #[arg(long, overrides_with = "sudo", help = LAB_NO_SUDO_HELP)]
    no_sudo: bool,
    #[arg(long, help = LAB_SUDO_NO_PROMPT_HELP)]
    sudo_no_prompt: bool,
}

#[derive(Debug, Args)]
pub struct LabFlags {
    #[arg(short, long, value_name = "NAME", help = LAB_SCENARIO_HELP)]
    scenario: Option<String>,
    #[arg(long, value_name = "FILE", help = LAB_TOPOLOGY_HELP)]
    topology: Option<PathBuf>,
    #[command(flatten)]
    sudo: SudoFlags,
}

#[derive(Debug, Args)]
pub struct DeployFlags {
    #[arg(
        long,
        value_name = "NAME",
        help = "Docker network to create; LAB_NETWORK_NAME, then the network setting of nobs.toml, else network-observability"
    )]
    network_name: Option<String>,
    #[arg(
        long,
        value_name = "CIDR",
        help = "Subnet of the network to create; LAB_SUBNET, else 198.51.100.0/24"
    )]
    subnet: Option<String>,
    #[arg(
        long,
        value_name = "SECONDS",
        default_value_t = 300,
        help = "Seconds to wait until the services and nodes run; 0 does not wait"
    )]
    wait: u64,
}

#[derive(Debug, Args)]
pub struct ServiceFlags {
    #[arg(short, long, value_name = "NAME", help = LAB_SCENARIO_HELP)]
    scenario: Option<String>,
    #[arg(
        long,
        value_name = "SECONDS",
        default_value_t = 300,
        help = "Seconds to wait until the services run; 0 does not wait"
    )]
    wait: u64,
}

#[derive(Debug, Subcommand)]
pub enum LabCommand {
    #[command(
        about = "Create the network, deploy the topology, start a scenario, then wait until the services and nodes run"
    )]
    Deploy {
        #[command(flatten)]
        flags: LabFlags,
        #[command(flatten)]
        deploy: DeployFlags,
    },
    #[command(about = "Take a scenario down and remove its volumes, then destroy the topology")]
    Destroy {
        #[command(flatten)]
        flags: LabFlags,
    },
    #[command(
        about = "Take every scenario down and remove its volumes, then destroy the topology"
    )]
    Purge {
        #[arg(long, value_name = "FILE", help = LAB_TOPOLOGY_HELP)]
        topology: Option<PathBuf>,
        #[command(flatten)]
        sudo: SudoFlags,
    },
    #[command(about = "List the containers of a scenario and the nodes of the topology")]
    Show {
        #[command(flatten)]
        flags: LabFlags,
    },
    #[command(
        about = "Take every scenario and the topology down, then deploy a scenario and wait until the services and nodes run"
    )]
    Prepare {
        #[command(flatten)]
        flags: LabFlags,
        #[command(flatten)]
        deploy: DeployFlags,
    },
    #[command(
        about = "Remove services and their anonymous volumes, start them again, then wait until they run"
    )]
    Update {
        #[arg(
            value_name = "SERVICE",
            help = "Services to update; all when none is given"
        )]
        services: Vec<String>,
        #[command(flatten)]
        service: ServiceFlags,
    },
    #[command(
        about = "Stop services, build their images, start them again, then wait until they run"
    )]
    Rebuild {
        #[arg(
            value_name = "SERVICE",
            help = "Services to rebuild; all when none is given"
        )]
        services: Vec<String>,
        #[command(flatten)]
        service: ServiceFlags,
    },
}

#[derive(Debug, Subcommand)]
pub enum UtilsCommand {
    #[command(about = "Write the nodes, addresses and prefixes of the environment into Nautobot")]
    LoadNautobot {
        #[command(flatten)]
        nautobot: NautobotFlags,
        #[arg(long, value_name = "FILE", help = LAB_TOPOLOGY_HELP)]
        topology: Option<PathBuf>,
        #[arg(
            long,
            value_name = "FILE",
            help = "Lab variables file, a relative path starts at the environment folder; containerlab/lab_vars.yml in the environment folder when none is given"
        )]
        extra_topology_vars: Option<PathBuf>,
    },
    #[command(
        about = "Delete the lab from Nautobot: every device in location lab, every prefix and address in namespace lab-default, and the objects load-nautobot writes"
    )]
    DeleteNautobot {
        #[command(flatten)]
        nautobot: NautobotFlags,
    },
}

#[derive(Debug, Args)]
pub struct ComposeFlags {
    #[arg(
        short,
        long,
        value_name = "FILE",
        help = "Compose file to use; docker-compose.yml of the environment folder when none is given"
    )]
    compose: Option<PathBuf>,
    #[arg(
        short,
        long,
        value_name = "NAME",
        conflicts_with = "compose",
        help = "Scenario to use; its file is chapters/NAME/docker-compose.yml in the environment folder"
    )]
    scenario: Option<String>,
    #[arg(
        short,
        long,
        value_name = "NAME",
        help = "Compose profile to enable; repeat the flag for several"
    )]
    profile: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum DockerCommand {
    #[command(about = "Build the images of the services")]
    Build {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Pull the images of the services")]
    Pull {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Run a command inside a running service")]
    Exec {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(help = "Service to run the command in")]
        service: String,
        #[arg(
            default_value = "bash",
            help = "Command to run; put words that start with a dash after --"
        )]
        command: Vec<OsString>,
    },
    #[command(about = "Start the services in the foreground, with their output")]
    Debug {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Start the services in the background")]
    Start {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Stop the services without removing them")]
    Stop {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Restart the services")]
    Restart {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Show the logs of the services")]
    Logs {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(short, long, help = "Keep showing new lines as they arrive")]
        follow: bool,
        #[arg(
            short,
            long,
            value_name = "N",
            help = "Show only the last N lines of each service"
        )]
        tail: Option<u32>,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "List the containers of the services, stopped ones included")]
    Ps {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Stop and remove the containers and networks of the lab")]
    Destroy {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(long, help = "Remove the named volumes too")]
        volumes: bool,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Stop and remove the containers of the services")]
    Rm {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(long, help = "Remove the anonymous volumes of the containers too")]
        volumes: bool,
        #[arg(long, help = "Do not ask for confirmation")]
        force: bool,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Pull the images of the services and recreate their containers")]
    Update {
        #[command(flatten)]
        flags: ComposeFlags,
        #[arg(long, help = "Give the recreated containers fresh anonymous volumes")]
        volumes: bool,
        #[arg(help = SERVICES_HELP)]
        services: Vec<String>,
    },
    #[command(about = "Manage Docker networks")]
    Network {
        #[arg(
            value_parser = NetworkActionParser,
            hide_possible_values = true,
            help = network_actions_help()
        )]
        action: NetworkAction,
        #[arg(short, long, help = "Name of the network")]
        name: Option<String>,
        #[arg(long, help = "Driver of a network to create")]
        driver: Option<String>,
        #[arg(long, help = "Subnet of a network to create")]
        subnet: Option<String>,
    },
}

pub fn run(cli: Cli, runner: &dyn Runner) -> i32 {
    VERBOSE.store(cli.verbose, Ordering::Relaxed);
    if matches!(
        cli.command,
        None | Some(Command::Sonda { .. } | Command::Tui { .. })
    ) {
        remove_blank_variables(&["SONDA_SERVER_URL", "SONDA_API_KEY"]);
    }
    if matches!(cli.command, Some(Command::Utils { .. })) {
        remove_blank_variables(&["NAUTOBOT_URL", "NAUTOBOT_SUPERUSER_API_TOKEN"]);
    }
    if matches!(cli.command, Some(Command::Device { .. })) {
        remove_blank_variables(&["NETWORK_AGENT_USER", "NETWORK_AGENT_PASSWORD"]);
    }
    if matches!(
        cli.command,
        Some(Command::Plain(_) | Command::Sot { .. } | Command::Workshop { .. })
    ) {
        let names: Vec<&str> = SERVICES
            .iter()
            .flat_map(|row| [row.setting, row.old_setting])
            .flatten()
            .chain([
                "GRAFANA_URL",
                "GRAFANA_USER",
                "GRAFANA_PASSWORD",
                "PREFLIGHT_OUT_DIR",
                "WEBHOOK_URL",
                "INFRAHUB_API_TOKEN",
                "SONDA_LOKI_SINK_URL",
                "SONDA_PROM_REMOTE_WRITE_URL",
                "SONDA_API_KEY",
            ])
            .collect();
        remove_blank_variables(&names);
    }
    let given = cli.environment.or_else(|| {
        std::env::var_os("NOBS_ENVIRONMENT")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
    });
    let given = given.as_deref();
    if let Some(Command::Action {
        command: ActionCommand::Run { name, rest },
    }) = &cli.command
    {
        return run_action(name, rest, given, cli.yes, runner);
    }
    let Some(command) = cli.command else {
        if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
            eprintln!("{}", Cli::command().render_help());
            return 2;
        }
        let flags = SondaFlags {
            server: None,
            api_key: None,
        };
        return open_screen(given, flags);
    };
    let found = found_lab(given);
    if let Some((name, target, way)) = gated(&command) {
        let environment = match &found {
            Ok(located) => located.as_ref().map(Located::environment),
            Err(error) => {
                eprintln!("nobs: {error}");
                return 1;
            }
        };
        let place = environment
            .as_ref()
            .map_or("this folder", |environment| &environment.name);
        let change = || {
            let target = match &command {
                Command::Device {
                    command: DeviceCommand::Push { name: device, .. },
                } => lines_to_push(given, device)
                    .map_or_else(|| target.clone(), |lines| format!("{lines} {target}")),
                _ => target.clone(),
            };
            let asked = format!("{name} {target} in {place}, {way}");
            match &command {
                Command::Device {
                    command:
                        DeviceCommand::Flap {
                            interface,
                            delay,
                            count,
                            ..
                        },
                } => {
                    let flap = Flap {
                        interface,
                        delay: Duration::from_secs(*delay),
                        count: *count,
                    };
                    format!("{asked}? {}", device::flap_effect(&flap))
                }
                _ => asked,
            }
        };
        if let Err(text) = permit(
            environment.as_ref(),
            name,
            way == BY_SSH,
            &change,
            cli.yes,
            &mut answered_on_terminal,
        ) {
            eprintln!("nobs: {text}");
            return 1;
        }
    }
    let command = match command {
        Command::Docker { command } => command,
        Command::Containerlab { command } => {
            return run_containerlab_command(command, given, runner)
        }
        Command::Lab { command } => return run_lab(command, given, runner),
        Command::Utils { command } => return run_utils(command, given),
        Command::Project { flags, command } => return run_project(flags, command, given, runner),
        Command::Device { command } => return run_device(command, given, &Ssh, local_terminal),
        Command::Sonda { flags, command } => {
            let dir = found
                .ok()
                .flatten()
                .map_or_else(|| PathBuf::from("."), |located| located.dir);
            return with_env(&dir, || run_sonda(flags, command));
        }
        Command::Tui { flags } => return open_screen(given, flags),
        Command::Plain(command) => {
            return in_environment(
                command.word(),
                command.needs_compose(),
                command.runs_in_every_folder(),
                given,
                |located, here| run_plain_command(command, located, here, given, runner),
            )
        }
        Command::Sot { command } => {
            return in_environment(command.word(), false, false, given, |located, _| {
                run_sot_command(command, located)
            })
        }
        Command::Workshop { command } => {
            return in_environment(command.word(), false, false, given, |located, _| {
                run_extra_command(command, located, runner)
            })
        }
        Command::Environment {
            command: EnvironmentCommand::List,
        } => return with_env(Path::new("."), || list_environments(given)),
        Command::Environment {
            command: EnvironmentCommand::Show,
        } => return in_environment("environment show", false, true, given, show_environment),
        Command::Setup => {
            return with_env(Path::new("."), || {
                in_current_folder(|here| run_setup(runner, here, given, &HOSTS, &mut io::stdout()))
            })
        }
        Command::Preflight => {
            return with_env(Path::new("."), || {
                in_current_folder(|here| run_preflight(runner, here, &HOSTS))
            })
        }
        Command::Action { .. } => return list_actions(found_environment(given).as_ref()),
    };
    match command {
        DockerCommand::Build { flags, services } => run_compose(flags, given, runner, |compose| {
            vec![compose.build_args(&services)]
        }),
        DockerCommand::Pull { flags, services } => run_compose(flags, given, runner, |compose| {
            vec![compose.pull_args(&services)]
        }),
        DockerCommand::Exec {
            flags,
            service,
            command,
        } => {
            let tty = std::io::stdin().is_terminal();
            run_compose(flags, given, runner, |compose| {
                vec![compose.exec_args(&service, &command, tty)]
            })
        }
        DockerCommand::Debug { flags, services } => run_compose(flags, given, runner, |compose| {
            vec![compose.debug_args(&services)]
        }),
        DockerCommand::Start { flags, services } => run_compose(flags, given, runner, |compose| {
            vec![compose.start_args(&services)]
        }),
        DockerCommand::Stop { flags, services } => run_compose(flags, given, runner, |compose| {
            vec![compose.stop_args(&services)]
        }),
        DockerCommand::Restart { flags, services } => {
            run_compose(flags, given, runner, |compose| {
                vec![compose.restart_args(&services)]
            })
        }
        DockerCommand::Logs {
            flags,
            follow,
            tail,
            services,
        } => run_compose(flags, given, runner, |compose| {
            vec![compose.logs_args(&services, follow, tail)]
        }),
        DockerCommand::Ps { flags, services } => run_compose(flags, given, runner, |compose| {
            vec![compose.ps_args(&services)]
        }),
        DockerCommand::Destroy {
            flags,
            volumes,
            services,
        } => run_compose(flags, given, runner, |compose| {
            vec![compose.destroy_args(&services, volumes)]
        }),
        DockerCommand::Rm {
            flags,
            volumes,
            force,
            services,
        } => run_compose(flags, given, runner, |compose| {
            vec![compose.rm_args(&services, volumes, force)]
        }),
        DockerCommand::Update {
            flags,
            volumes,
            services,
        } => run_compose(flags, given, runner, |compose| {
            Vec::from(compose.update_args(&services, volumes))
        }),
        DockerCommand::Network {
            action,
            name,
            driver,
            subnet,
        } => with_env(Path::new("."), || {
            let needs_name = !matches!(action, NetworkAction::Ls | NetworkAction::Prune);
            if needs_name && name.is_none() {
                eprintln!("nobs: network {} needs --name", action.word());
                return 2;
            }
            run_docker(
                runner,
                &network_args(
                    action,
                    name.as_deref(),
                    driver.as_deref(),
                    subnet.as_deref(),
                ),
            )
        }),
    }
}

const BY_COMPOSE: &str = "with docker compose";
const BY_LAB: &str = "with docker compose and containerlab";
const BY_CONTAINERLAB: &str = "with containerlab";
const BY_SSH: &str = "over SSH";
const BY_SIMULATOR: &str = "in the simulator";
const BY_API: &str = "through the API of each service";
const BY_SOT: &str = "in the source of truth";
const BY_NAUTOBOT: &str = "in Nautobot";
const ON_THIS_MACHINE: &str = "on this machine";
const EVERY_SERVICE: &str = "every service";
const WORKSHOP: &str = "the workshop";
const TOPOLOGY: &str = "the topology";

fn services_named(services: &[String]) -> String {
    if services.is_empty() {
        EVERY_SERVICE.to_string()
    } else {
        services.join(" ")
    }
}

fn chapter_named(scenario: Option<&str>) -> String {
    scenario.map_or("the lab".to_string(), |name| format!("chapter {name}"))
}

fn gated(command: &Command) -> Option<(&'static str, String, &'static str)> {
    let text = str::to_string;
    Some(match command {
        Command::Docker { command } => match command {
            DockerCommand::Build { services, .. } => {
                ("build", services_named(services), BY_COMPOSE)
            }
            DockerCommand::Pull { services, .. } => ("pull", services_named(services), BY_COMPOSE),
            DockerCommand::Exec { service, .. } => ("exec", service.clone(), BY_COMPOSE),
            DockerCommand::Debug { services, .. } => {
                ("debug", services_named(services), BY_COMPOSE)
            }
            DockerCommand::Start { services, .. } => {
                ("start", services_named(services), BY_COMPOSE)
            }
            DockerCommand::Stop { services, .. } => ("stop", services_named(services), BY_COMPOSE),
            DockerCommand::Restart { services, .. } => {
                ("restart", services_named(services), BY_COMPOSE)
            }
            DockerCommand::Logs { services, .. } => ("logs", services_named(services), BY_COMPOSE),
            DockerCommand::Ps { .. } => return None,
            DockerCommand::Destroy { services, .. } => {
                ("destroy", services_named(services), BY_COMPOSE)
            }
            DockerCommand::Rm { services, .. } => ("remove", services_named(services), BY_COMPOSE),
            DockerCommand::Update { services, .. } => {
                ("update", services_named(services), BY_COMPOSE)
            }
            DockerCommand::Network {
                action: NetworkAction::Ls | NetworkAction::Inspect,
                ..
            } => return None,
            DockerCommand::Network { action, name, .. } => (
                "network",
                name.clone().unwrap_or_else(|| text(action.word())),
                "with docker",
            ),
        },
        Command::Containerlab { command } => match command {
            ContainerlabCommand::Deploy { .. } => {
                ("containerlab-deploy", text(TOPOLOGY), BY_CONTAINERLAB)
            }
            ContainerlabCommand::Destroy { .. } => {
                ("containerlab-destroy", text(TOPOLOGY), BY_CONTAINERLAB)
            }
            ContainerlabCommand::Inspect { .. } => {
                ("containerlab-inspect", text(TOPOLOGY), BY_CONTAINERLAB)
            }
        },
        Command::Lab { command } => match command {
            LabCommand::Deploy { flags, .. } => (
                "lab-deploy",
                chapter_named(flags.scenario.as_deref()),
                BY_LAB,
            ),
            LabCommand::Destroy { flags } => (
                "lab-destroy",
                chapter_named(flags.scenario.as_deref()),
                BY_LAB,
            ),
            LabCommand::Purge { .. } => ("lab-purge", text("every scenario"), BY_LAB),
            LabCommand::Show { flags } => {
                ("lab-show", chapter_named(flags.scenario.as_deref()), BY_LAB)
            }
            LabCommand::Prepare { flags, .. } => (
                "lab-prepare",
                chapter_named(flags.scenario.as_deref()),
                BY_LAB,
            ),
            LabCommand::Update { services, .. } => {
                ("lab-update", services_named(services), BY_COMPOSE)
            }
            LabCommand::Rebuild { services, .. } => {
                ("lab-rebuild", services_named(services), BY_COMPOSE)
            }
        },
        Command::Utils { command } => match command {
            UtilsCommand::LoadNautobot { .. } => ("nautobot-load", text("the lab"), BY_NAUTOBOT),
            UtilsCommand::DeleteNautobot { .. } => {
                ("nautobot-delete", text("the lab"), BY_NAUTOBOT)
            }
        },
        Command::Project { command, .. } => match command {
            ProjectCommand::Render { check: true } => return None,
            ProjectCommand::Render { check: false } => (
                "project-render",
                text("the containerlab files"),
                ON_THIS_MACHINE,
            ),
            ProjectCommand::Deploy { .. } => ("project-deploy", text(TOPOLOGY), BY_CONTAINERLAB),
        },
        Command::Device { command } => match command {
            DeviceCommand::Fetch { name } => ("fetch", name.clone(), BY_SSH),
            DeviceCommand::Run { name, .. } => ("run", name.clone(), BY_SSH),
            DeviceCommand::Shell { name } => ("shell", name.clone(), BY_SSH),
            DeviceCommand::Render { .. } => return None,
            DeviceCommand::Push { name, .. } => ("push", format!("to {name}"), BY_SSH),
            DeviceCommand::Check { .. } => ("check", text("every device"), BY_SSH),
            DeviceCommand::Flap {
                name, interface, ..
            } => ("flap", format!("{interface} on {name}"), BY_SSH),
        },
        Command::Sonda { command, .. } => match command {
            SondaCommand::Delete { id } => ("scenario-delete", id.clone(), BY_SIMULATOR),
            SondaCommand::Load { file } => {
                ("scenario-load", file.display().to_string(), BY_SIMULATOR)
            }
            SondaCommand::Event { file } => ("event", file.display().to_string(), BY_SIMULATOR),
            SondaCommand::List => ("scenarios", text("every scenario"), BY_SIMULATOR),
            SondaCommand::Health
            | SondaCommand::Ready
            | SondaCommand::Show { .. }
            | SondaCommand::Stats { .. }
            | SondaCommand::Metrics
            | SondaCommand::Version => return None,
        },
        Command::Tui { .. } => return None,
        Command::Plain(command) => match command {
            PlainCommand::Up { services, .. } => ("up", services_named(services), BY_COMPOSE),
            PlainCommand::Down => ("down", text(EVERY_SERVICE), BY_COMPOSE),
            PlainCommand::Destroy => ("destroy", text(EVERY_SERVICE), BY_COMPOSE),
            PlainCommand::Restart { services } => ("restart", services_named(services), BY_COMPOSE),
            PlainCommand::Ps { .. }
            | PlainCommand::Alerts { .. }
            | PlainCommand::Devices { .. } => return None,
            PlainCommand::Logs { service, .. } => (
                "logs",
                service.clone().unwrap_or_else(|| text(EVERY_SERVICE)),
                BY_COMPOSE,
            ),
            PlainCommand::Exec { service, .. } => ("exec", service.clone(), BY_COMPOSE),
            PlainCommand::Build { services } => ("build", services_named(services), BY_COMPOSE),
            PlainCommand::Status { .. } => ("status", text(EVERY_SERVICE), BY_API),
            PlainCommand::Silences { .. } => ("silences", text("the alerts service"), BY_API),
            PlainCommand::Maintenance { flags } => ("maintenance", flags.device.clone(), BY_SOT),
            PlainCommand::FlapInterface { flags } => (
                "flap",
                format!("{} on {}", flags.interface, flags.device),
                BY_SIMULATOR,
            ),
            PlainCommand::Incident { flags } => ("incident", flags.device.clone(), BY_SIMULATOR),
            PlainCommand::Scenarios { .. } => ("scenarios", text("every scenario"), BY_SIMULATOR),
        },
        Command::Sot { command } => match command {
            SotCommand::Load { .. } => ("sot-load", text("the lab variables"), BY_SOT),
            SotCommand::Schema { .. } => ("sot-schema", text("a schema"), BY_SOT),
        },
        Command::Workshop { command } => match command {
            ExtraCommand::Rca { .. }
            | ExtraCommand::Evidence { .. }
            | ExtraCommand::Page { .. } => return None,
            ExtraCommand::Cycle { flags } => (
                "cycle",
                format!("{} and {}", flags.device, flags.peer),
                BY_API,
            ),
            ExtraCommand::TryIt { .. } => ("try-it", text(WORKSHOP), BY_API),
            ExtraCommand::Reset { .. } => (
                "reset",
                text(WORKSHOP),
                "through the API of each service and docker compose",
            ),
            ExtraCommand::Preflight { .. } => (
                "workshop-preflight",
                text(WORKSHOP),
                "in the simulator and through the API of each service",
            ),
        },
        Command::Environment { .. } | Command::Preflight | Command::Action { .. } => return None,
        Command::Setup => ("setup", text("the .env file"), ON_THIS_MACHINE),
    })
}

fn permit(
    environment: Option<&Environment>,
    name: &str,
    over_ssh: bool,
    change: &dyn Fn() -> String,
    yes: bool,
    answer: &mut dyn FnMut(&str) -> Option<bool>,
) -> Result<(), String> {
    let action = actions::action(name).unwrap_or_else(|| panic!("no action {name} in the table"));
    match actions::rule_over(environment, action, over_ssh) {
        Verdict::Run => Ok(()),
        Verdict::Deny(text) => Err(text),
        Verdict::Ask if yes => Ok(()),
        Verdict::Ask => match answer(&change()) {
            Some(true) => Ok(()),
            Some(false) => Err(format!("{name}: not done")),
            None => Err(NEEDS_A_YES.to_string()),
        },
    }
}

fn answered_on_terminal(change: &str) -> Option<bool> {
    if !io::stdin().is_terminal() {
        eprintln!("{change}");
        return None;
    }
    let mark = if change.ends_with('.') { "" } else { "?" };
    eprint!("{change}{mark} y/n ");
    let mut answer = String::new();
    let _ = io::stdin().read_line(&mut answer);
    Some(says_yes(&answer))
}

fn lines_to_push(given: Option<&Path>, device: &str) -> Option<String> {
    let located = locate(&current_folder().ok()?, given).ok()?;
    load_env(&located.dir).ok()?;
    let node = ssh_node(&located, device).ok()?;
    let text = node_intended(&located, &node).ok()?;
    Some(counted(intended::line_count(&text), "line"))
}

fn found_lab(given: Option<&Path>) -> Result<Option<Located>, String> {
    match locate(&current_folder()?, given) {
        Ok(located) => Ok(Some(located)),
        Err(LocateError::NotFound) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn found_environment(given: Option<&Path>) -> Option<Environment> {
    found_lab(given)
        .ok()
        .flatten()
        .as_ref()
        .map(Located::environment)
}

fn run_action(
    name: &str,
    rest: &[String],
    given: Option<&Path>,
    yes: bool,
    runner: &dyn Runner,
) -> i32 {
    let Some(action) = actions::action(name) else {
        eprintln!("nobs: no action {name}; nobs action list shows them");
        return 1;
    };
    let mut words = vec![OsString::from("nobs")];
    if let Some(dir) = given {
        words.extend([OsString::from("--environment"), dir.into()]);
    }
    if yes {
        words.push(OsString::from("--yes"));
    }
    let (path, rest) = match (name, rest) {
        ("flap", [device, interface, options @ ..]) => {
            let reach = found_environment(given).map(|environment| environment.devices.reach);
            let (path, mut words): (&[&str], Vec<&str>) = match reach {
                Some(Reach::Ssh) => (&["device", "flap"], vec![device, interface]),
                _ => (&["flap-interface"], vec!["-d", device, "-i", interface]),
            };
            words.extend(options.iter().map(String::as_str));
            (path, words.into_iter().map(str::to_string).collect())
        }
        _ => (action.commands[0], rest.to_vec()),
    };
    words.extend(action_words(path, &rest).into_iter().map(OsString::from));
    match Cli::try_parse_from(words) {
        Ok(cli) => run(cli, runner),
        Err(error) if error.kind() == clap::error::ErrorKind::MissingRequiredArgument => {
            eprintln!("{}", action_usage(action));
            2
        }
        Err(error) => error.exit(),
    }
}

fn action_usage(action: &actions::Action) -> String {
    let root = Cli::command();
    let command = action.commands[0].iter().fold(&root, |command, word| {
        command
            .find_subcommand(word)
            .expect("every command path parses")
    });
    let mut usage = format!("Usage: nobs action run {}", action.name);
    let mut values = Vec::new();
    for argument in command
        .get_arguments()
        .filter(|argument| argument.is_required_set() && !argument.is_hide_set())
    {
        let value = argument
            .get_value_names()
            .and_then(|names| names.first())
            .map_or_else(|| argument.get_id().to_string(), |name| name.to_string())
            .to_lowercase();
        let value = if value == "name" {
            "device".to_string()
        } else {
            value
        };
        match argument.get_long() {
            Some(long) => usage.push_str(&format!(" --{long} <{value}>")),
            None => usage.push_str(&format!(" <{value}>")),
        }
        values.push(value);
    }
    let has = |value: &str| values.iter().any(|given| given == value);
    let hint = if has("interface") {
        Some("nobs devices lists the devices; the screen (nobs) lists the interfaces of a device in its interfaces tab")
    } else if has("device") {
        Some("nobs devices lists the devices")
    } else if has("service") {
        Some("nobs ps lists the services")
    } else if has("id") {
        Some("nobs scenarios lists the scenarios and their ids")
    } else {
        None
    };
    match hint {
        Some(hint) => format!("{usage}\n{hint}"),
        None => usage,
    }
}

fn action_words(path: &[&str], rest: &[String]) -> Vec<String> {
    let root = Cli::command();
    let (last, parents) = path.split_last().expect("every action has a command path");
    let parent = parents.iter().fold(&root, |command, word| {
        command
            .find_subcommand(word)
            .expect("every command path parses")
    });
    let takes_value = |word: &str| {
        let long = word.strip_prefix("--")?.split('=').next()?;
        parent
            .get_arguments()
            .find(|argument| argument.get_long() == Some(long))
            .map(|argument| argument.get_action().takes_values() && !word.contains('='))
    };
    let (mut moved, mut kept) = (Vec::new(), Vec::new());
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match takes_value(word) {
            Some(value) => {
                moved.push(word.clone());
                if value {
                    moved.extend(words.next().cloned());
                }
            }
            None => kept.push(word.clone()),
        }
    }
    parents
        .iter()
        .map(|word| word.to_string())
        .chain(moved)
        .chain([last.to_string()])
        .chain(kept)
        .collect()
}

fn list_actions(environment: Option<&Environment>) -> i32 {
    let mut lines = vec![["NAME", "KIND", "ON", "WAYS", "HERE"].map(String::from)];
    lines.extend(actions::ACTIONS.iter().map(|action| {
        [
            action.name.to_string(),
            format!("{:?}", action.kind).to_lowercase(),
            format!("{:?}", action.on).to_lowercase(),
            ways_here(environment, action),
            runs_here(environment, action),
        ]
    }));
    let name = environment.map_or("this folder", |environment| &environment.name);
    let count = counted(actions::ACTIONS.len(), "action");
    let reads: Vec<&str> = actions::ACTIONS
        .iter()
        .filter(|action| action.kind == actions::Kind::Read)
        .map(|action| action.name)
        .collect();
    let frame = Frame {
        title: &[name, &count],
        header: true,
        states: &[],
        links: &[],
        closing: Some(format!(
            "[actions] read covers the read actions of this table: {}; commands that only show something, such as ps or alerts, are outside the rule",
            reads.join(", ")
        )),
    };
    println!("{}", styled::table(styled::stdout_paint(), frame, &lines));
    0
}

fn ways_here(environment: Option<&Environment>, action: &actions::Action) -> String {
    let ways: Vec<String> = action
        .ways
        .iter()
        .filter(|way| match (way, environment) {
            (Way::Simulated, Some(environment)) => environment.devices.reach == Reach::Simulated,
            (Way::Ssh, Some(environment)) => environment.devices.reach == Reach::Ssh,
            _ => true,
        })
        .map(|way| match way {
            Way::Simulated => "simulated".to_string(),
            Way::Ssh => "ssh".to_string(),
            Way::Api(service) => format!("api {service}"),
            Way::Docker => "docker".to_string(),
            Way::Local => "local".to_string(),
        })
        .collect();
    if ways.is_empty() {
        "none".to_string()
    } else {
        ways.join(", ")
    }
}

fn runs_here(environment: Option<&Environment>, action: &actions::Action) -> String {
    let over_ssh = environment.map(|environment| environment.devices.reach) == Some(Reach::Ssh);
    match (
        actions::rule_over(environment, action, over_ssh),
        actions::missing(environment, action),
    ) {
        (Verdict::Deny(text), _) => format!("no: {text}"),
        (_, Some(need)) => format!("no: {need}"),
        (Verdict::Run, None) => "yes".to_string(),
        (Verdict::Ask, None) => "asks first".to_string(),
    }
}

fn with_env(dir: &Path, arm: impl FnOnce() -> i32) -> i32 {
    if let Err(message) = load_env(dir) {
        eprintln!("nobs: {message}");
        return 1;
    }
    arm()
}

fn in_lab(given: Option<&Path>, arm: impl FnOnce(&Located) -> i32) -> i32 {
    match current_folder().and_then(|here| locate(&here, given).map_err(|error| error.to_string()))
    {
        Ok(located) => with_env(&located.dir, || arm(&located)),
        Err(message) => {
            eprintln!("nobs: {message}");
            1
        }
    }
}

fn in_environment(
    word: &str,
    needs_compose: bool,
    in_every_folder: bool,
    given: Option<&Path>,
    arm: impl FnOnce(&Located, &Path) -> i32,
) -> i32 {
    let here = match current_folder() {
        Ok(here) => here,
        Err(message) => {
            eprintln!("nobs: {message}");
            return 1;
        }
    };
    if let Some(error) = bad_settings_upward(&here) {
        eprintln!("nobs: {error}");
        return 1;
    }
    match locate(&here, given) {
        Ok(Located {
            kind: Kind::BookLab(_),
            ..
        }) if needs_compose => {
            eprintln!("nobs: {word} does not work in a book lab; use nobs lab deploy and the other nobs lab commands");
            1
        }
        Ok(
            located @ Located {
                kind: Kind::Environment(_) | Kind::BookLab(Some(_)),
                ..
            },
        ) => with_env(&located.dir, || arm(&located, &here)),
        Ok(located) if in_every_folder => with_env(&located.dir, || arm(&located, &here)),
        Ok(_) | Err(LocateError::NotFound) => {
            eprintln!("nobs: {word} needs an environment with a nobs.toml");
            1
        }
        Err(error) => {
            eprintln!("nobs: {error}");
            1
        }
    }
}

fn current_folder() -> Result<PathBuf, String> {
    std::env::current_dir().map_err(|error| format!("cannot read the current folder: {error}"))
}

fn bad_settings_upward(here: &Path) -> Option<LocateError> {
    match locate(here, None) {
        Err(error @ LocateError::Settings { .. }) => Some(error),
        _ => None,
    }
}

fn in_current_folder(arm: impl FnOnce(&Path) -> i32) -> i32 {
    match current_folder() {
        Ok(here) => arm(&here),
        Err(message) => {
            eprintln!("nobs: {message}");
            1
        }
    }
}

fn environment_list(here: &Path, given: Option<&Path>) -> Result<Vec<Found>, String> {
    if let Some(error) = bad_settings_upward(here) {
        return Err(error.to_string());
    }
    let mut found = find_environments(here);
    match locate(here, given) {
        Ok(Located {
            dir,
            kind: Kind::Environment(environment) | Kind::BookLab(Some(environment)),
        }) => found.push(Found::Readable {
            name: environment.name,
            title: environment.title,
            folder: here.join(dir),
        }),
        Ok(_) | Err(LocateError::NotFound) => {}
        Err(error) => return Err(error.to_string()),
    }
    found.sort();
    found.dedup_by(|a, b| a.folder() == b.folder());
    Ok(found)
}

fn list_environments(given: Option<&Path>) -> i32 {
    in_current_folder(|here| match environment_list(here, given) {
        Ok(found) => {
            match styled::stdout_paint() {
                Some(paint) if !found.is_empty() => {
                    println!("{}", environments_box(paint, &found))
                }
                _ => {
                    for environment in &found {
                        println!("{}", environment_line(environment));
                    }
                }
            }
            0
        }
        Err(message) => {
            eprintln!("nobs: {message}");
            1
        }
    })
}

fn show_environment(located: &Located, here: &Path) -> i32 {
    let process = |name: &str| std::env::var(name).ok();
    let prometheus = Prometheus::new(status::address(Service::Metrics, &[], &[&process]))
        .with_timeout(FOUND_WAIT);
    let environment = located.environment();
    let devices = match &environment.sot.backend {
        Backend::File { path } => FileSource::new(&located.dir.join(path)).devices().ok(),
        _ => None,
    };
    let named: Option<Vec<&str>> = devices
        .as_ref()
        .map(|devices| devices.iter().map(|device| device.name.as_str()).collect());
    let found = found_row(
        &prometheus,
        &environment.observability.names,
        named.as_deref(),
    );
    println!(
        "{}",
        environment_table(located, here, &found, styled::stdout_paint())
    );
    0
}

fn found_row(prometheus: &Prometheus, names: &Names, devices: Option<&[&str]>) -> String {
    let Ok(samples) = prometheus.samples(&names.selector()) else {
        return "metrics not reached".to_string();
    };
    let interfaces = samples.iter().any(|sample| {
        let metric = sample.labels.get("__name__");
        metric == Some(&names.interface_state) || metric == Some(&names.interface_admin)
    });
    let titles: Vec<&str> = interfaces
        .then_some("interfaces")
        .into_iter()
        .chain(
            names::found(names, &samples, devices)
                .into_iter()
                .map(names::Kind::title),
        )
        .collect();
    if titles.is_empty() {
        "nothing yet".to_string()
    } else {
        titles.join(", ")
    }
}

fn environment_table(located: &Located, here: &Path, found: &str, paint: Option<Paint>) -> String {
    let environment = located.environment();
    let from_file = matches!(located.kind, Kind::Environment(_) | Kind::BookLab(Some(_)));
    let file = match from_file {
        true => FILE.to_string(),
        false => format!("none; found as {}", found_as(located)),
    };
    let note = if from_file {
        "read and checked"
    } else {
        "default"
    };
    let observability = &environment.observability;
    let setting = |service| status::row(service).setting.unwrap_or_default();
    let rows = [
        ("name", environment.name.clone()),
        ("title", environment.title.clone()),
        ("folder", here.join(&located.dir).display().to_string()),
        ("file", file),
        ("sot", sot_row(&environment.sot)),
        ("devices", devices_row(located, &environment.devices, note)),
        (
            "observability",
            format!(
                "metrics {}, logs {}, alerts {} ({note}; addresses come from {}, {} and {})",
                system_row(&observability.metrics),
                system_row(&observability.logs),
                system_row(&observability.alerts),
                setting(Service::Metrics),
                setting(Service::Logs),
                setting(Service::Alerts)
            ),
        ),
        ("found", found.to_string()),
        ("services", services_row(&environment.services.host)),
        (
            "actions",
            format!(
                "read {}, write {} ({note}; every action follows it)",
                allow_word(environment.actions.read),
                allow_word(environment.actions.write)
            ),
        ),
        (
            "extras",
            match environment.workshop {
                Some(_) => "[workshop] block: nobs workshop rca, evidence, cycle, page, try-it, reset, preflight".to_string(),
                None => "none".to_string(),
            },
        ),
    ]
    .map(|(key, value)| [key.to_string(), value]);
    let frame = Frame {
        title: &["environment", &environment.name],
        header: false,
        states: &[],
        links: &[],
        closing: None,
    };
    styled::table(paint, frame, &rows)
}

fn found_as(located: &Located) -> &'static str {
    match located.kind {
        Kind::BookLab(_) => "a book lab",
        _ if located.nodes() == Some(Nodes::Project) => "a project",
        _ if located.compose(None).is_file() => "a compose environment",
        _ => "a topology",
    }
}

fn shown(backend: &str, version: &Option<String>) -> String {
    match version {
        Some(version) => format!("{backend} {version} (shown only)"),
        None => backend.to_string(),
    }
}

fn sot_row(sot: &Sot) -> String {
    let mut parts = Vec::new();
    match &sot.backend {
        Backend::Infrahub { load_from, schema } => {
            parts.push(shown("infrahub", &sot.version));
            if let Some(schema) = schema {
                parts.push(format!("schema {}", schema.display()));
            }
            if let Some(load_from) = load_from {
                parts.push(format!("load_from {}", load_from.display()));
            }
        }
        Backend::File { path } => {
            parts.push(shown("file", &sot.version));
            parts.push(format!("path {}", path.display()));
        }
        Backend::NoFile => parts.push(
            "none: add containerlab/lab_vars.yml or a nobs.toml with a [sot] block".to_string(),
        ),
    }
    parts.join("; ")
}

fn devices_row(located: &Located, devices: &Devices, note: &str) -> String {
    let reach = match devices.reach {
        Reach::Simulated => "simulated",
        Reach::Ssh => "ssh",
    };
    let mut parts = vec![format!(
        "{reach} ({note}; shown only, it does not change how nobs reaches devices)"
    )];
    let topology = located.topology();
    if topology.is_file() || devices.topology.is_some() {
        let shown = topology.strip_prefix(&located.dir).unwrap_or(&topology);
        parts.push(format!("topology {}", shown.display()));
    }
    if let Some(network) = located.network() {
        parts.push(format!("network {network}"));
    }
    parts.join("; ")
}

fn system_row(system: &System) -> String {
    shown(&system.backend, &system.version)
}

fn services_row(host: &Host) -> String {
    match host {
        Host::Compose { file, project } => {
            let mut row = format!("compose; file {}", file.display());
            if let Some(project) = project {
                row.push_str(&format!("; project {project}"));
            }
            row
        }
        Host::External => "external".to_string(),
    }
}

fn allow_word(allow: Allow) -> &'static str {
    match allow {
        Allow::Allow => "allow",
        Allow::Ask => "ask",
        Allow::Deny => "deny",
    }
}

fn check_lines(checks: &[Check]) -> Vec<String> {
    checks
        .iter()
        .map(|check| {
            let status = check.status.word();
            format!("{:<7}  {status:<4}  {}", check.name, check.detail)
                .trim_end()
                .to_string()
        })
        .collect()
}

fn print_preflight(runner: &dyn Runner, dir: &Path, hosts: &[&str], word: &str) -> bool {
    let checks = preflight(runner, dir, hosts);
    println!("{}", checks_text(&checks, word, styled::stdout_paint()));
    checks.iter().all(|check| check.status != Status::Fail)
}

fn checks_text(checks: &[Check], word: &str, paint: Option<Paint>) -> String {
    let failed: Vec<&str> = checks
        .iter()
        .filter(|check| check.status == Status::Fail)
        .map(|check| check.name.as_str())
        .collect();
    let closing = (!failed.is_empty())
        .then(|| format!("Fix {}, then run nobs {word} again.", failed.join(" and ")));
    styled::checks(paint, &["this machine"], checks, closing)
}

fn run_preflight(runner: &dyn Runner, dir: &Path, hosts: &[&str]) -> i32 {
    i32::from(!print_preflight(runner, dir, hosts, "preflight"))
}

fn bootstrap_message(dir: &Path, outcome: Bootstrap) -> String {
    match outcome {
        Bootstrap::Copied => format!("created {}/.env from .env.example", dir.display()),
        Bootstrap::Kept => format!("kept {}/.env", dir.display()),
        Bootstrap::NoExample => format!("no .env.example in {}", dir.display()),
    }
}

fn run_setup(
    runner: &dyn Runner,
    here: &Path,
    given: Option<&Path>,
    hosts: &[&str],
    out: &mut dyn Write,
) -> i32 {
    if !print_preflight(runner, here, hosts, "setup") {
        return 1;
    }
    match locate(here, given) {
        Ok(located) => return bootstrap_and_say(&located.dir, true, out).unwrap_or(0),
        Err(LocateError::NotFound) => {}
        Err(error) => {
            eprintln!("nobs: {error}");
            return 1;
        }
    }
    let environments = match environment_list(here, given) {
        Ok(environments) => environments,
        Err(message) => {
            eprintln!("nobs: {message}");
            return 1;
        }
    };
    match styled::stdout_paint() {
        Some(paint) if !environments.is_empty() => {
            let _ = writeln!(out, "{}", environments_box(paint, &environments));
        }
        _ => {
            for environment in &environments {
                let _ = writeln!(out, "{}", environment_line(environment));
            }
        }
    }
    let closing = if environments.is_empty() {
        "no environment found here or below, so no .env was created"
    } else if environments
        .iter()
        .all(|environment| matches!(environment, Found::Refused { .. }))
    {
        "no environment here that nobs can read, so no .env was created"
    } else {
        "no environment here, so no .env was created; run nobs setup -e <folder> to create one"
    };
    let _ = writeln!(out, "{closing}");
    0
}

fn environment_row(found: &Found) -> [String; 3] {
    let (name, title) = match found {
        Found::Readable { name, title, .. } => (name, title.clone()),
        Found::Refused { name, reason, .. } => (name, format!("refused: {reason}")),
    };
    [name.clone(), title, found.folder().display().to_string()]
}

fn environment_line(found: &Found) -> String {
    environment_row(found).join("  ")
}

fn environments_box(paint: Paint, found: &[Found]) -> String {
    let mut lines = vec![["NAME", "TITLE", "FOLDER"].map(String::from)];
    lines.extend(found.iter().map(environment_row));
    let frame = Frame {
        title: &["environments"],
        header: true,
        states: &[],
        links: &[],
        closing: None,
    };
    styled::table_narrowing(Some(paint), frame, &lines, Some(1))
}

fn bootstrap_and_say(dir: &Path, say_kept: bool, out: &mut dyn Write) -> Option<i32> {
    match bootstrap(dir) {
        Ok(Bootstrap::Kept) if !say_kept => None,
        Ok(outcome) => {
            let _ = writeln!(out, "{}", bootstrap_message(dir, outcome));
            None
        }
        Err(error) => {
            eprintln!("nobs: {error}");
            Some(1)
        }
    }
}

fn guard(located: &Located, here: &Path, given: Option<&Path>, runner: &dyn Runner) -> Option<i32> {
    let environments = match environment_list(here, given) {
        Ok(environments) => environments,
        Err(message) => {
            eprintln!("nobs: {message}");
            return Some(1);
        }
    };
    for environment in environments {
        let Found::Readable {
            title, folder: dir, ..
        } = environment
        else {
            continue;
        };
        let Some(project) = locate(here, Some(&dir))
            .ok()
            .and_then(|other| other.project().map(str::to_string))
        else {
            continue;
        };
        if Some(project.as_str()) == located.project() {
            continue;
        }
        match foreign_containers(runner, &project) {
            Ok(names) if names.is_empty() => {}
            Ok(mut names) => {
                names.sort();
                eprintln!(
                    "nobs: containers of the {title} environment are present and share names and ports with this one: {}; run nobs -e {} down first",
                    names.join(", "),
                    dir.display()
                );
                return Some(1);
            }
            Err(message) => {
                eprintln!("nobs: {message}");
                return Some(1);
            }
        }
    }
    None
}

fn print_urls() {
    let process = |name: &str| std::env::var(name).ok();
    println!("{}", addresses_table(styled::stdout_paint(), &process));
}

fn addresses_table(paint: Option<Paint>, place: Place<'_>) -> String {
    let frame = Frame {
        title: &["addresses"],
        header: false,
        states: &[],
        links: &[1],
        closing: None,
    };
    let lines: Vec<[String; 2]> = status::targets(&Urls::from_lookup(&[place]))
        .iter()
        .map(|target| {
            [
                status::row(target.service).label(),
                status::without_login(&target.base),
            ]
        })
        .collect();
    styled::table(paint, frame, &lines)
}

impl PlainCommand {
    fn word(&self) -> &'static str {
        match self {
            Self::Up { .. } => "up",
            Self::Down => "down",
            Self::Destroy => "destroy",
            Self::Restart { .. } => "restart",
            Self::Ps { .. } => "ps",
            Self::Logs { .. } => "logs",
            Self::Exec { .. } => "exec",
            Self::Build { .. } => "build",
            Self::Status { .. } => "status",
            Self::Alerts { .. } => "alerts",
            Self::Silences { .. } => "silences",
            Self::Devices { .. } => "devices",
            Self::Maintenance { .. } => "maintenance",
            Self::FlapInterface { .. } => "flap-interface",
            Self::Incident { .. } => "incident",
            Self::Scenarios { .. } => "scenarios",
        }
    }

    fn needs_compose(&self) -> bool {
        matches!(
            self,
            Self::Up { .. }
                | Self::Down
                | Self::Destroy
                | Self::Restart { .. }
                | Self::Ps { .. }
                | Self::Logs { .. }
                | Self::Exec { .. }
                | Self::Build { .. }
        )
    }

    fn runs_in_every_folder(&self) -> bool {
        matches!(self, Self::Devices { .. })
    }
}

impl SotCommand {
    fn word(&self) -> &'static str {
        match self {
            Self::Load { .. } => "sot load",
            Self::Schema { .. } => "sot schema",
        }
    }
}

impl ExtraCommand {
    fn word(&self) -> &'static str {
        match self {
            Self::Rca { .. } => "workshop rca",
            Self::Evidence { .. } => "workshop evidence",
            Self::Cycle { .. } => "workshop cycle",
            Self::Page { .. } => "workshop page",
            Self::TryIt { .. } => "workshop try-it",
            Self::Reset { .. } => "workshop reset",
            Self::Preflight { .. } => "workshop preflight",
        }
    }
}

fn run_plain_command(
    command: PlainCommand,
    located: &Located,
    here: &Path,
    given: Option<&Path>,
    runner: &dyn Runner,
) -> i32 {
    let stack = || compose_in(located, None);
    match command {
        PlainCommand::Up {
            build, services, ..
        } => {
            if let Some(code) = guard(located, here, given, runner) {
                return code;
            }
            if let Some(code) = bootstrap_and_say(&located.dir, false, &mut io::stdout()) {
                return code;
            }
            let code = run_compose_file(stack(), runner, |compose| {
                vec![compose.up_args(&services, build)]
            });
            if code == 0 {
                print_urls();
            }
            code
        }
        PlainCommand::Down => {
            run_compose_file(stack(), runner, |compose| vec![compose.down_args()])
        }
        PlainCommand::Destroy => run_compose_file(stack(), runner, |compose| {
            vec![compose.destroy_args(&[], true)]
        }),
        PlainCommand::Restart { services } => {
            if let Some(code) = guard(located, here, given, runner) {
                return code;
            }
            if !services.is_empty() {
                return run_compose_file(stack(), runner, |compose| {
                    vec![compose.restart_args(&services)]
                });
            }
            let code = run_compose_file(stack(), runner, |compose| {
                vec![
                    compose.down_args(),
                    compose.build_args(&[]),
                    compose.up_args(&[], false),
                ]
            });
            if code == 0 {
                print_urls();
            }
            code
        }
        PlainCommand::Ps { services } => {
            run_compose_file(stack(), runner, |compose| vec![compose.ps_args(&services)])
        }
        PlainCommand::Logs {
            service,
            tail,
            follow,
            no_follow,
        } => run_compose_file(stack(), runner, |compose| {
            vec![compose.logs_args(service.as_slice(), follow || !no_follow, Some(tail))]
        }),
        PlainCommand::Exec { service, command } => {
            let tty = std::io::stdin().is_terminal();
            run_compose_file(stack(), runner, |compose| {
                vec![compose.exec_args(&service, &command, tty)]
            })
        }
        PlainCommand::Build { services } => {
            if let Some(code) = guard(located, here, given, runner) {
                return code;
            }
            run_compose_file(stack(), runner, |compose| {
                vec![
                    compose.build_args(&services),
                    compose.up_args(&services, false),
                ]
            })
        }
        PlainCommand::Status { flags } => run_status(flags, &located.environment().name),
        PlainCommand::Alerts { flags } => {
            run_alerts(flags, &located.environment().observability.names)
        }
        PlainCommand::Silences { flags } => run_silences(flags),
        PlainCommand::Devices { flags } => run_devices(flags, located),
        PlainCommand::Maintenance { flags } => run_maintenance(flags, located),
        PlainCommand::FlapInterface { flags } => {
            flap_by(located, &flags.device.clone(), FlapBy::Simulator(flags))
        }
        PlainCommand::Incident { flags } => run_incident(flags),
        PlainCommand::Scenarios { flags } => run_scenarios(flags),
    }
}

fn run_sot_command(command: SotCommand, located: &Located) -> i32 {
    match command {
        SotCommand::Load { flags } => run_load_infrahub(flags, located),
        SotCommand::Schema {
            schema:
                SchemaArgs {
                    path,
                    remote,
                    infrahub,
                },
        } => match schema_file(located, path.as_ref(), or_on_the_command_line("sot schema")) {
            Ok(file) => run_schema_load(&file, remote, infrahub),
            Err(error) => infrahub_failed(error),
        },
    }
}

fn needs_infrahub(word: &str) -> String {
    format!("{word} needs [sot] backend = \"infrahub\"")
}

fn or_on_the_command_line(word: &str) -> String {
    format!(
        "{}, or a schema file on the command line",
        needs_infrahub(word)
    )
}

fn schema_file(
    located: &Located,
    given: Option<&PathBuf>,
    without_infrahub: String,
) -> Result<PathBuf, String> {
    let missing = match located.environment().sot.backend {
        Backend::Infrahub {
            schema: Some(schema),
            ..
        } => return Ok(located.dir.join(given.unwrap_or(&schema))),
        Backend::Infrahub { schema: None, .. } => "sot.schema: missing in nobs.toml".to_string(),
        Backend::File { .. } | Backend::NoFile => without_infrahub,
    };
    given.map(|file| located.dir.join(file)).ok_or(missing)
}

fn lab_vars_file(located: &Located, given: Option<PathBuf>) -> PathBuf {
    let load_from = match located.environment().sot.backend {
        Backend::Infrahub { load_from, .. } => load_from,
        Backend::File { .. } | Backend::NoFile => None,
    };
    located.dir.join(
        given
            .or(load_from)
            .unwrap_or_else(|| PathBuf::from("lab_vars.yml")),
    )
}

fn run_extra_command(command: ExtraCommand, located: &Located, runner: &dyn Runner) -> i32 {
    let environment = located.environment();
    let Some(extras) = &environment.workshop else {
        eprintln!(
            "nobs: {} needs a [workshop] block in nobs.toml",
            command.word()
        );
        return 1;
    };
    match command {
        ExtraCommand::Rca { flags } => run_rca(flags, located),
        ExtraCommand::Evidence { flags } => run_evidence(flags, located, extras),
        ExtraCommand::Cycle { flags } => run_cycle(flags, located),
        ExtraCommand::Page { flags } => run_page(flags, located),
        ExtraCommand::TryIt { flags } => run_try_it(flags, located),
        ExtraCommand::Reset { flags } => run_reset(flags, located, extras, runner),
        ExtraCommand::Preflight { flags } => run_workshop_preflight(flags, located),
    }
}

fn compose_in(located: &Located, scenario: Option<&str>) -> Compose {
    let compose = Compose::new(located.compose(scenario));
    match located.project() {
        Some(name) => compose.project(name),
        None => compose,
    }
}

impl ComposeFlags {
    fn options(&self, compose: Compose) -> Compose {
        self.profile.iter().fold(
            compose.verbose(VERBOSE.load(Ordering::Relaxed)),
            |compose, profile| compose.with_profile(profile),
        )
    }
}

fn run_compose(
    flags: ComposeFlags,
    given: Option<&Path>,
    runner: &dyn Runner,
    lists: impl FnOnce(&Compose) -> Vec<Vec<OsString>>,
) -> i32 {
    match &flags.compose {
        Some(file) => with_env(Path::new("."), || {
            run_compose_file(flags.options(Compose::new(file)), runner, lists)
        }),
        None => in_lab(given, |located| {
            let compose = compose_in(located, flags.scenario.as_deref());
            run_compose_file(flags.options(compose), runner, lists)
        }),
    }
}

fn run_compose_file(
    compose: Compose,
    runner: &dyn Runner,
    lists: impl FnOnce(&Compose) -> Vec<Vec<OsString>>,
) -> i32 {
    if !compose.file().is_file() {
        eprintln!("nobs: compose file not found: {}", compose.file().display());
        return 1;
    }
    for args in lists(&compose) {
        let code = if args.starts_with(&compose.build_args(&[])) {
            docker_code(build_folded(runner, &args))
        } else {
            run_docker(runner, &args)
        };
        if code != 0 {
            return code;
        }
    }
    0
}

fn build_folded(runner: &dyn Runner, args: &[OsString]) -> io::Result<i32> {
    if VERBOSE.load(Ordering::Relaxed) {
        return runner.run(Compose::PROGRAM, args);
    }
    println!("building the images; nobs --verbose shows the build log");
    let output = runner.run_captured(Compose::PROGRAM, args)?;
    if output.code == 0 {
        let lines = output.stdout.lines().count() + output.stderr.lines().count();
        println!("build done; {lines} lines of build log folded");
    } else {
        print!("{}", output.stdout);
        eprint!("{}", output.stderr);
    }
    Ok(output.code)
}

fn run_containerlab_command(
    command: ContainerlabCommand,
    given: Option<&Path>,
    runner: &dyn Runner,
) -> i32 {
    match command {
        ContainerlabCommand::Deploy { flags } => run_containerlab(
            "containerlab deploy",
            flags,
            given,
            runner,
            Containerlab::deploy_args,
        ),
        ContainerlabCommand::Destroy { flags } => run_containerlab(
            "containerlab destroy",
            flags,
            given,
            runner,
            Containerlab::destroy_args,
        ),
        ContainerlabCommand::Inspect { flags } => run_containerlab(
            "containerlab inspect",
            flags,
            given,
            runner,
            Containerlab::inspect_args,
        ),
    }
}

fn run_containerlab(
    command: &str,
    flags: ContainerlabFlags,
    given: Option<&Path>,
    runner: &dyn Runner,
    args: impl FnOnce(&Containerlab) -> Vec<OsString>,
) -> i32 {
    let sudo = flags.sudo || !flags.no_sudo;
    let no_prompt = flags.sudo_no_prompt;
    match flags.topology {
        Some(topology) => with_env(Path::new("."), || {
            run_topology(command, topology, sudo, no_prompt, runner, args)
        }),
        None => in_lab(given, |located| {
            run_topology(command, located.topology(), sudo, no_prompt, runner, args)
        }),
    }
}

fn run_topology(
    command: &str,
    topology: PathBuf,
    sudo: bool,
    no_prompt: bool,
    runner: &dyn Runner,
    args: impl FnOnce(&Containerlab) -> Vec<OsString>,
) -> i32 {
    let text = match read_topology(&topology) {
        Ok(text) => text,
        Err(code) => return code,
    };
    match checked_containerlab(command, topology, &text, sudo, no_prompt, runner) {
        Ok(containerlab) => run_with(&containerlab, runner, args),
        Err(code) => code,
    }
}

fn checked_containerlab(
    command: &str,
    topology: PathBuf,
    text: &str,
    sudo: bool,
    no_prompt: bool,
    runner: &dyn Runner,
) -> Result<Containerlab, i32> {
    let containerlab = Containerlab::new(topology)
        .sudo(sudo)
        .no_prompt(no_prompt)
        .preserve_env(env_names(text));
    if sudo && no_prompt {
        refuse_sudo_prompt(command, &containerlab, runner)?;
    }
    Ok(containerlab)
}

fn refuse_sudo_prompt(
    command: &str,
    containerlab: &Containerlab,
    runner: &dyn Runner,
) -> Result<(), i32> {
    let fails = |output: std::io::Result<Output>| output.is_ok_and(|output| output.code != 0);
    if fails(runner.output(containerlab.program(), &containerlab.version_args()))
        && fails(runner.output_quiet(Containerlab::SUDO, &os_strings(&["-n", "true"])))
    {
        eprintln!("{}", sudo_refused_line(command));
        return Err(1);
    }
    Ok(())
}

fn run_with(
    containerlab: &Containerlab,
    runner: &dyn Runner,
    args: impl FnOnce(&Containerlab) -> Vec<OsString>,
) -> i32 {
    let program = containerlab.program();
    match runner.run(program, &args(containerlab)) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("nobs: cannot run {program}: {error}");
            1
        }
    }
}

fn read_topology(topology: &Path) -> Result<String, i32> {
    topology_text(topology).map_err(said)
}

fn topology_text(topology: &Path) -> Result<String, String> {
    if !topology.is_file() {
        return Err(format!("topology file not found: {}", topology.display()));
    }
    fs::read_to_string(topology).map_err(|error| unreadable_line(topology, error))
}

fn unreadable_topology(topology: &Path, error: impl std::fmt::Display) -> i32 {
    said(unreadable_line(topology, error))
}

fn unreadable_line(topology: &Path, error: impl std::fmt::Display) -> String {
    format!("cannot read topology file: {}: {error}", topology.display())
}

fn said(line: String) -> i32 {
    eprintln!("nobs: {line}");
    1
}

fn run_device(
    command: DeviceCommand,
    given: Option<&Path>,
    transport: &dyn Transport,
    terminal: impl FnOnce() -> Option<Box<dyn Terminal>>,
) -> i32 {
    in_lab(given, |located| {
        if let DeviceCommand::Flap {
            name,
            interface,
            delay,
            count,
        } = &command
        {
            let flap = Flap {
                interface,
                delay: Duration::from_secs(*delay),
                count: *count,
            };
            return flap_by(located, name, FlapBy::Ssh(&flap, transport));
        }
        let (topology, nodes) = match device_nodes(located) {
            Ok(found) => found,
            Err(code) => return code,
        };
        let answered = |name: &str, asked: Option<&str>| {
            device_answer(name, asked, &topology, &nodes, transport)
                .map(|output| pass_through(&output, &mut io::stdout(), &mut io::stderr()))
        };
        let (name, outcome) = match &command {
            DeviceCommand::Fetch { name } => (name, answered(name, None)),
            DeviceCommand::Run { name, command } => (name, answered(name, Some(command))),
            DeviceCommand::Shell { name } => {
                let Some(terminal) = terminal() else {
                    eprintln!("nobs: the shell needs a terminal");
                    return 1;
                };
                (
                    name,
                    device_shell(name, &topology, &nodes, transport, terminal),
                )
            }
            DeviceCommand::Render { name } => {
                return render_device(name, located, &topology, &nodes);
            }
            DeviceCommand::Push { name, save } => {
                let node = match topology_node(name, &topology, &nodes) {
                    Ok(node) => node,
                    Err(error) => {
                        device_says(&mut io::stderr(), PUSH, name, error);
                        return 1;
                    }
                };
                return push_device(
                    node,
                    transport,
                    &|node| node_intended(located, node),
                    save.as_deref(),
                    &mut io::stdout(),
                    &mut io::stderr(),
                );
            }
            DeviceCommand::Flap { .. } => unreachable!("flap returns before the topology is read"),
            DeviceCommand::Check { save } => {
                return check_devices(
                    &nodes,
                    &|node| node_intended(located, node),
                    transport,
                    save.as_deref(),
                    &mut io::stdout(),
                    &mut io::stderr(),
                );
            }
        };
        match outcome {
            Ok(code) => code,
            Err(error) => {
                eprintln!("{}", device::error_line(name, &error));
                1
            }
        }
    })
}

fn device_nodes(located: &Located) -> Result<(PathBuf, Vec<TopologyNode>), i32> {
    lab_nodes(located).map_err(said)
}

fn lab_nodes(located: &Located) -> Result<(PathBuf, Vec<TopologyNode>), String> {
    if matches!(located.kind, Kind::Environment(_)) && located.nodes().is_none() {
        return Err(format!(
            "device commands need a lab with containerlab nodes; {} is an environment with a nobs.toml and no topology",
            located.dir.display()
        ));
    }
    let topology = located.topology();
    let text = topology_text(&topology)?;
    let nodes = lab::topology_nodes(&text).map_err(|error| unreadable_line(&topology, error))?;
    Ok((topology, nodes))
}

fn render_device(name: &str, located: &Located, topology: &Path, nodes: &[TopologyNode]) -> i32 {
    match rendered(name, located, topology, nodes) {
        Ok(text) => {
            print!("{text}");
            0
        }
        Err(error) => {
            eprintln!("nobs: render {name}: {error}");
            1
        }
    }
}

fn rendered(
    name: &str,
    located: &Located,
    topology: &Path,
    nodes: &[TopologyNode],
) -> Result<String, String> {
    let node = topology_node(name, topology, nodes).map_err(|error| error.to_string())?;
    node_intended(located, node).map_err(|failure| failure.to_string())
}

fn node_intended(located: &Located, node: &TopologyNode) -> Result<String, Failure> {
    let (_, source) = sot::open(
        &located.environment(),
        &located.dir,
        None,
        None,
        None,
        &|name| std::env::var(name).ok(),
    );
    intended(
        &located.dir,
        &node.name,
        &node.kind,
        source.as_deref().map_err(String::clone),
    )
}

fn push_device(
    node: &TopologyNode,
    transport: &dyn Transport,
    intended_of: &dyn Fn(&TopologyNode) -> Result<String, Failure>,
    save: Option<&Path>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> i32 {
    if !made_folder(save, err) {
        return 1;
    }
    if let Some(folder) = save {
        // made_folder only proves the folder can be made; a taken push makes it again and says so if it stayed.
        let _ = fs::remove_dir(folder);
    }
    let name = &node.name;
    let text = match intended_of(node) {
        Ok(text) => text,
        Err(failure) => {
            device_says(err, PUSH, name, failure);
            return 1;
        }
    };
    let count = intended::line_count(&text);
    if count == 0 {
        device_says(err, PUSH, name, "the intended configuration has no line");
        return 1;
    }
    match device::push(node, transport, &text, &mut || true) {
        Err(error) => {
            let _ = writeln!(err, "{}", device::error_line(name, &error));
            1
        }
        Ok(Pushed::Declined) => unreachable!("the rule asked before the push"),
        Ok(Pushed::Refused(output)) => {
            pass_through(&output, out, err);
            device_says(
                err,
                PUSH,
                name,
                "the device refused the push; its configuration is as before",
            );
            1
        }
        Ok(Pushed::NotKnown(error)) => {
            let _ = writeln!(err, "{}", device::error_line(name, &error));
            let _ = writeln!(err, "{}", device::not_known_line(name));
            3
        }
        Ok(Pushed::Taken(output)) => {
            pass_through(&output, out, err);
            let _ = writeln!(out, "{}", device::pushed_line(name, count));
            let fetched = check_devices(
                std::slice::from_ref(node),
                &|_| Ok(text.clone()),
                transport,
                save,
                out,
                err,
            );
            if fetched == 0 {
                0
            } else {
                3
            }
        }
    }
}

const PUSH: &str = "push";
const FLAP: &str = "flap";

fn device_says(err: &mut impl Write, verb: &str, name: &str, words: impl std::fmt::Display) {
    let _ = writeln!(err, "nobs: {verb} {name}: {words}");
}

const NEEDS_A_YES: &str = "needs a yes; run it in a terminal, or add --yes";

enum FlapBy<'a> {
    Simulator(FlapInterfaceFlags),
    Ssh(&'a Flap<'a>, &'a dyn Transport),
}

fn flap_by(located: &Located, device: &str, by: FlapBy) -> i32 {
    match by {
        FlapBy::Simulator(flags) => run_flap_interface(flags, located),
        FlapBy::Ssh(flap, transport) => match ssh_node(located, device) {
            Ok(node) => flap_device(
                &node,
                transport,
                flap,
                &mut std::thread::sleep,
                &mut io::stdout(),
                &mut io::stderr(),
            ),
            Err(why) => {
                eprintln!(
                    "nobs: flap cannot run over SSH on {device} ({why}); it can run: simulated"
                );
                1
            }
        },
    }
}

fn ssh_node(located: &Located, device: &str) -> Result<TopologyNode, String> {
    let (topology, nodes) = lab_nodes(located).map_err(|_| "no topology".to_string())?;
    let node = topology_node(device, &topology, &nodes).map_err(|error| error.to_string())?;
    device::driver(&node.kind).map_err(|error| error.to_string())?;
    Ok(node.clone())
}

fn flap_device(
    node: &TopologyNode,
    transport: &dyn Transport,
    flap: &Flap,
    wait: &mut dyn FnMut(Duration),
    out: &mut impl Write,
    err: &mut impl Write,
) -> i32 {
    let name = &node.name;
    let interface = flap.interface;
    let seconds = counted(flap.delay.as_secs(), "second");
    let mut ran = false;
    let flapped = device::flap(node, transport, flap, &mut || true, wait, &mut |_, turn| {
        if !ran {
            ran = true;
            let _ = writeln!(
                out,
                "flap started over SSH: {name} {interface} goes down for {seconds}, {}",
                counted(flap.count, "time")
            );
        }
        let _ = match turn {
            Turn::Down => writeln!(out, "{name}  {interface} down for {seconds}"),
            Turn::Back => writeln!(out, "{name}  {interface} back"),
        };
    });
    match flapped {
        Err(error) => {
            let _ = writeln!(err, "{}", device::error_line(name, &error));
            1
        }
        Ok(Flapped::Declined) => unreachable!("the rule asked before the flap"),
        Ok(Flapped::Unfit(unfit)) => {
            let _ = writeln!(err, "{}", device::unfit_line(name, &unfit));
            1
        }
        Ok(Flapped::Disabled) => {
            device_says(
                err,
                FLAP,
                name,
                format_args!("{interface} is disabled already; nothing sent"),
            );
            1
        }
        Ok(Flapped::Refused(output)) => {
            pass_through(&output, out, err);
            device_says(
                err,
                FLAP,
                name,
                "the device refused the flap; its configuration is as before",
            );
            1
        }
        Ok(Flapped::NotKnown(error)) => {
            let _ = writeln!(err, "{}", device::error_line(name, &error));
            device_says(
                err,
                FLAP,
                name,
                format_args!(
                    "not known whether the device took the flap; it takes it back by itself after {seconds}"
                ),
            );
            3
        }
        Ok(Flapped::NotBack(last)) => {
            match last {
                NotBack::ReadFailed(error) => {
                    let _ = writeln!(err, "{}", device::error_line(name, &error));
                }
                NotBack::Refused(output) => {
                    pass_through(&output, out, err);
                }
                NotBack::StillDisabled => {}
            }
            device_says(
                err,
                FLAP,
                name,
                format_args!("not known whether {interface} is back"),
            );
            4
        }
        Ok(Flapped::Back) => {
            let _ = writeln!(out, "flap done: {name} {interface} is back");
            0
        }
    }
}

fn says_yes(answer: &str) -> bool {
    answer.trim() == "y"
}

fn check_devices(
    nodes: &[TopologyNode],
    intended_of: &dyn Fn(&TopologyNode) -> Result<String, Failure>,
    transport: &dyn Transport,
    save: Option<&Path>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> i32 {
    if !made_folder(save, err) {
        return 1;
    }
    let width = check::width(nodes);
    let mut unsaved = false;
    let readings = check::walk(nodes, transport, intended_of, &mut |reading| {
        let _ = writeln!(out, "{}", check::line(width, reading));
        if let Some(folder) = save {
            if let Err(error) = check::save(folder, reading) {
                if let Some(path) = check::file(folder, reading) {
                    cannot_make(err, &path, &error);
                }
                unsaved = true;
            }
        }
    });
    check::exit_code(&readings).max(i32::from(unsaved))
}

fn made_folder(save: Option<&Path>, err: &mut impl Write) -> bool {
    if let Some(folder) = save {
        if let Err(error) = check::make_folder(folder) {
            cannot_make(err, folder, &error);
            return false;
        }
    }
    true
}

fn cannot_make(err: &mut impl Write, path: &Path, error: &io::Error) {
    let _ = writeln!(err, "nobs: cannot make {}: {error}", path.display());
}

fn device_answer(
    name: &str,
    asked: Option<&str>,
    topology: &Path,
    nodes: &[TopologyNode],
    transport: &dyn Transport,
) -> Result<Output, device::Error> {
    device_step(name, topology, nodes, |host, login, driver| {
        transport.run(host, login, asked.unwrap_or(driver.running_config))
    })
}

fn device_shell(
    name: &str,
    topology: &Path,
    nodes: &[TopologyNode],
    transport: &dyn Transport,
    mut terminal: Box<dyn Terminal>,
) -> Result<i32, device::Error> {
    device_step(name, topology, nodes, |host, login, _| {
        transport.shell(host, login, terminal.as_mut())
    })
}

fn topology_node<'a>(
    name: &str,
    topology: &Path,
    nodes: &'a [TopologyNode],
) -> Result<&'a TopologyNode, device::Error> {
    nodes
        .iter()
        .find(|node| node.name == name)
        .ok_or_else(|| device::Error::NotANode(topology.to_path_buf()))
}

fn device_step<T>(
    name: &str,
    topology: &Path,
    nodes: &[TopologyNode],
    inside: impl FnOnce(&str, &Credentials, device::Driver) -> Result<T, device::Error>,
) -> Result<T, device::Error> {
    device::step(topology_node(name, topology, nodes)?, inside)
}

struct RawMode<R: FnMut(bool) -> io::Result<()>> {
    switch: R,
}

impl<R: FnMut(bool) -> io::Result<()>> RawMode<R> {
    fn on(mut switch: R) -> io::Result<Self> {
        switch(true)?;
        Ok(RawMode { switch })
    }
}

impl<R: FnMut(bool) -> io::Result<()>> Drop for RawMode<R> {
    fn drop(&mut self) {
        let _ = (self.switch)(false);
    }
}

struct LocalTerminal<R: FnMut(bool) -> io::Result<()>> {
    switch: Option<R>,
    raw: Option<RawMode<R>>,
    out: io::Stdout,
}

impl<R: FnMut(bool) -> io::Result<()>> LocalTerminal<R> {
    fn new(switch: R) -> Self {
        LocalTerminal {
            switch: Some(switch),
            raw: None,
            out: io::stdout(),
        }
    }
}

impl<R: FnMut(bool) -> io::Result<()>> Terminal for LocalTerminal<R> {
    fn kind(&self) -> String {
        terminal_type(std::env::var("TERM").ok())
    }

    fn size(&self) -> (u16, u16) {
        crossterm::terminal::size().unwrap_or((80, 24))
    }

    fn keys(&mut self) -> io::Result<Box<dyn Read + Send>> {
        if let Some(switch) = self.switch.take() {
            self.raw = Some(RawMode::on(switch)?);
        }
        Ok(Box::new(io::stdin()))
    }

    fn screen(&mut self) -> &mut dyn Write {
        &mut self.out
    }
}

fn local_terminal() -> Option<Box<dyn Terminal>> {
    io::stdin()
        .is_terminal()
        .then(|| Box::new(LocalTerminal::new(raw_mode)) as Box<dyn Terminal>)
}

fn raw_mode(on: bool) -> io::Result<()> {
    if on {
        crossterm::terminal::enable_raw_mode()
    } else {
        crossterm::terminal::disable_raw_mode()
    }
}

fn terminal_type(term: Option<String>) -> String {
    given(term).unwrap_or_else(|| "xterm".to_string())
}

fn pass_through(output: &Output, out: &mut impl Write, err: &mut impl Write) -> i32 {
    let _ = out.write_all(output.stdout.as_bytes());
    let _ = err.write_all(output.stderr.as_bytes());
    output.code
}

fn run_project(
    flags: ProjectFlags,
    command: ProjectCommand,
    given: Option<&Path>,
    runner: &dyn Runner,
) -> i32 {
    let sudo = flags.sudo || !flags.no_sudo;
    in_lab(given, |located| {
        let outputs = match project::outputs(&located.dir, flags.project.as_deref()) {
            Ok(outputs) => outputs,
            Err(message) => {
                eprintln!("nobs: project: {message}");
                return 1;
            }
        };
        match command {
            ProjectCommand::Render { check: true } => check_project(&located.dir, &outputs),
            ProjectCommand::Render { check: false } => write_project(&located.dir, &outputs),
            ProjectCommand::Deploy { sudo_no_prompt } => {
                let text = outputs
                    .iter()
                    .find(|(relative, _)| relative == project::TOPOLOGY)
                    .map_or("", |(_, text)| text);
                let containerlab = match checked_containerlab(
                    "project deploy",
                    located.dir.join(project::TOPOLOGY),
                    text,
                    sudo,
                    sudo_no_prompt,
                    runner,
                ) {
                    Ok(containerlab) => containerlab,
                    Err(code) => return code,
                };
                let code = write_project(&located.dir, &outputs);
                if code != 0 {
                    return code;
                }
                run_with(&containerlab, runner, Containerlab::deploy_args)
            }
        }
    })
}

fn write_project(dir: &Path, outputs: &[(String, String)]) -> i32 {
    for (relative, text) in outputs {
        let path = dir.join(relative);
        let written = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&path, text));
        if let Err(error) = written {
            eprintln!("nobs: project: cannot write {relative}: {error}");
            return 1;
        }
        println!("wrote {relative}");
    }
    0
}

fn check_project(dir: &Path, outputs: &[(String, String)]) -> i32 {
    let mut differs = false;
    for ((relative, _), written) in outputs.iter().zip(project::compare(dir, outputs)) {
        if written != project::Written::Same {
            println!("would write {relative}");
            differs = true;
        }
    }
    i32::from(differs)
}

fn run_lab(command: LabCommand, given: Option<&Path>, runner: &dyn Runner) -> i32 {
    in_lab(given, |located| {
        match run_lab_command(command, located, runner) {
            Ok(()) => 0,
            Err(code) => code,
        }
    })
}

fn run_utils(command: UtilsCommand, given: Option<&Path>) -> i32 {
    in_lab(given, |located| {
        let result = match command {
            UtilsCommand::LoadNautobot {
                nautobot,
                topology,
                extra_topology_vars,
            } => load_nautobot(nautobot, topology, extra_topology_vars, located),
            UtilsCommand::DeleteNautobot { nautobot } => delete_nautobot(nautobot, located),
        };
        match result {
            Ok(()) => 0,
            Err(code) => code,
        }
    })
}

fn nautobot_client(
    name: &str,
    flags: NautobotFlags,
    located: &Located,
) -> Result<(Nautobot, String), i32> {
    let other = match located.kind {
        Kind::BookLab(_) => None,
        Kind::Environment(_) => Some("an environment with a nobs.toml"),
        Kind::LabcliLab => Some("a labcli lab"),
    };
    if let Some(kind) = other {
        eprintln!(
            "nobs: utils {name} needs the book lab (chapters/ and containerlab/lab.yml); {} is {kind}",
            located.dir.display()
        );
        return Err(1);
    }
    let url = given(flags.nautobot_url)
        .or_else(|| given(std::env::var("NAUTOBOT_URL").ok()))
        .unwrap_or_else(|| NAUTOBOT_URL.to_string());
    let Some(token) = given(flags.nautobot_token)
        .or_else(|| given(std::env::var("NAUTOBOT_SUPERUSER_API_TOKEN").ok()))
    else {
        eprintln!("nobs: utils {name}: {NAUTOBOT_TOKEN_REQUIRED}");
        return Err(1);
    };
    if url.starts_with("https://") {
        eprintln!(
            "nobs: utils {name}: {}: this build of nobs has no TLS; use an http:// URL",
            status::without_login(&url)
        );
        return Err(1);
    }
    let shown = status::without_login(url.trim_end_matches('/'));
    Ok((Nautobot::new(&url, &token), shown))
}

fn read_nautobot_file(path: &Path) -> Result<String, i32> {
    fs::read_to_string(path).map_err(|error| {
        eprintln!(
            "nobs: utils load-nautobot: cannot read {}: {error}",
            path.display()
        );
        1
    })
}

fn nautobot_failed(name: &str, error: NautobotError) -> i32 {
    eprintln!("nobs: utils {name}: {error}");
    1
}

fn load_nautobot(
    flags: NautobotFlags,
    topology: Option<PathBuf>,
    extra_topology_vars: Option<PathBuf>,
    located: &Located,
) -> Result<(), i32> {
    let (nautobot, url) = nautobot_client("load-nautobot", flags, located)?;
    let topology = topology.map_or_else(|| located.topology(), |file| located.dir.join(file));
    let vars = extra_topology_vars.map_or_else(
        || located.dir.join("containerlab/lab_vars.yml"),
        |file| located.dir.join(file),
    );
    let topology_text = read_nautobot_file(&topology)?;
    let vars_text = read_nautobot_file(&vars)?;
    let load = nautobot
        .load(&topology_text, &vars_text, &mut |kind, display, outcome| {
            let done = match outcome {
                Outcome::Created => "created",
                Outcome::Updated => "updated",
            };
            println!("{kind} {display} {done}");
        })
        .map_err(|error| nautobot_failed("load-nautobot", error))?;
    println!("{}", nautobot_table(&load));
    let objects: usize = load
        .rows
        .iter()
        .map(|(_, created, updated)| created + updated)
        .sum();
    println!(
        "Done: {} across {}. Open Nautobot at {url}.",
        counted(objects, "object"),
        counted(load.rows.len(), "type")
    );
    Ok(())
}

fn delete_nautobot(flags: NautobotFlags, located: &Located) -> Result<(), i32> {
    let (nautobot, _) = nautobot_client("delete-nautobot", flags, located)?;
    let deleted = nautobot
        .delete(&mut |kind, count| println!("{kind}: {count} deleted"))
        .map_err(|error| nautobot_failed("delete-nautobot", error))?;
    let objects: usize = deleted.rows.iter().map(|(_, count)| count).sum();
    println!("Done: {} deleted.", counted(objects, "object"));
    Ok(())
}

fn nautobot_table(load: &Load) -> String {
    let header = ["Object type", "Created", "Updated", "Total"].map(String::from);
    let mut lines = vec![header];
    lines.extend(load.rows.iter().map(|(kind, created, updated)| {
        [
            kind.clone(),
            created.to_string(),
            updated.to_string(),
            (created + updated).to_string(),
        ]
    }));
    pad_lines(&lines)
}

fn run_lab_command(command: LabCommand, located: &Located, runner: &dyn Runner) -> Result<(), i32> {
    let other = match located.kind {
        Kind::BookLab(_) => None,
        Kind::Environment(_) => Some("an environment with a nobs.toml"),
        Kind::LabcliLab => Some("a labcli lab"),
    };
    if let Some(kind) = other {
        eprintln!(
            "nobs: lab commands need the book lab (chapters/ and containerlab/lab.yml); {} is {kind}",
            located.dir.display()
        );
        return Err(1);
    }
    match command {
        LabCommand::Deploy { flags, deploy } => {
            let scenario = lab_scenario(flags.scenario.as_deref(), located, "deploy")?;
            let (network, subnet) = lab_network(&deploy, located);
            LabRun::new("deploy", located, runner, &flags)?.deploy(
                &scenario,
                &network,
                &subnet,
                Duration::from_secs(deploy.wait),
            )
        }
        LabCommand::Destroy { flags } => {
            let scenario = lab_scenario(flags.scenario.as_deref(), located, "destroy")?;
            LabRun::new("destroy", located, runner, &flags)?
                .destroy(&scenario, &lab_network_name(None, located))
        }
        LabCommand::Purge { topology, sudo } => {
            let flags = LabFlags {
                scenario: None,
                topology,
                sudo,
            };
            LabRun::new("purge", located, runner, &flags)?.purge(&lab_network_name(None, located))
        }
        LabCommand::Show { flags } => {
            let scenario = lab_scenario(flags.scenario.as_deref(), located, "show")?;
            LabRun::new("show", located, runner, &flags)?.show(&scenario)
        }
        LabCommand::Prepare { flags, deploy } => {
            let scenario = lab_scenario(flags.scenario.as_deref(), located, "prepare")?;
            let (network, subnet) = lab_network(&deploy, located);
            LabRun::new("prepare", located, runner, &flags)?.prepare(
                &scenario,
                &network,
                &subnet,
                Duration::from_secs(deploy.wait),
            )
        }
        LabCommand::Update { services, service } => {
            let scenario = lab_scenario(service.scenario.as_deref(), located, "update")?;
            LabRun::without_topology("update", located, runner).update(
                &services,
                &scenario,
                Duration::from_secs(service.wait),
            )
        }
        LabCommand::Rebuild { services, service } => {
            let scenario = lab_scenario(service.scenario.as_deref(), located, "rebuild")?;
            LabRun::without_topology("rebuild", located, runner).rebuild(
                &services,
                &scenario,
                Duration::from_secs(service.wait),
            )
        }
    }
}

fn lab_variable(name: &str) -> Option<String> {
    given(std::env::var(name).ok())
}

fn lab_network_name(flag: Option<String>, located: &Located) -> String {
    given(flag)
        .or_else(|| lab_variable("LAB_NETWORK_NAME"))
        .unwrap_or_else(|| located.network().unwrap_or(lab::NETWORK).to_string())
}

fn lab_network(flags: &DeployFlags, located: &Located) -> (String, String) {
    let network = lab_network_name(flags.network_name.clone(), located);
    let subnet = given(flags.subnet.clone())
        .or_else(|| lab_variable("LAB_SUBNET"))
        .unwrap_or_else(|| lab::SUBNET.to_string());
    (network, subnet)
}

fn lab_scenario(scenario: Option<&str>, located: &Located, command: &str) -> Result<String, i32> {
    let known = lab::scenarios(&located.dir).map_err(|error| {
        eprintln!("nobs: lab {command}: cannot list scenarios: {error}");
        1
    })?;
    let print_known = || {
        if !known.is_empty() {
            eprintln!("known: {}", known.join(", "));
        }
    };
    match given(scenario.map(str::to_string)).or_else(|| lab_variable("LAB_SCENARIO")) {
        None => {
            eprintln!("nobs: lab {command} needs --scenario NAME or LAB_SCENARIO");
            print_known();
            Err(2)
        }
        Some(name) if known.contains(&name) => Ok(name),
        Some(name) => {
            eprintln!(
                "nobs: no scenario named {name} under {}/chapters",
                located.dir.display()
            );
            print_known();
            Err(1)
        }
    }
}

fn lab_sudo(flags: &SudoFlags) -> Result<bool, i32> {
    if flags.sudo {
        return Ok(true);
    }
    if flags.no_sudo {
        return Ok(false);
    }
    let Some(value) = lab_variable("LAB_SUDO") else {
        return Ok(false);
    };
    lab::truth(&value).map_err(|_| {
        eprintln!("nobs: LAB_SUDO must be true or false, not {value}");
        2
    })
}

fn os_strings(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

struct Topology {
    containerlab: Containerlab,
    text: String,
}

struct LabRun<'a, Topo> {
    command: &'static str,
    located: &'a Located,
    runner: &'a dyn Runner,
    topology: Topo,
}

fn service_names(services: &[String]) -> String {
    if services.is_empty() {
        "all services".to_string()
    } else {
        services.join(", ")
    }
}

impl<'a> LabRun<'a, Topology> {
    fn new(
        command: &'static str,
        located: &'a Located,
        runner: &'a dyn Runner,
        flags: &LabFlags,
    ) -> Result<Self, i32> {
        let sudo = lab_sudo(&flags.sudo)?;
        let file = match &flags.topology {
            Some(file) => located.dir.join(file),
            None => located.topology(),
        };
        let text = read_topology(&file)?;
        let containerlab = checked_containerlab(
            &format!("lab {command}"),
            file,
            &text,
            sudo,
            flags.sudo.sudo_no_prompt,
            runner,
        )?;
        Ok(Self {
            command,
            located,
            runner,
            topology: Topology { containerlab, text },
        })
    }
}

impl<'a> LabRun<'a, ()> {
    fn without_topology(
        command: &'static str,
        located: &'a Located,
        runner: &'a dyn Runner,
    ) -> Self {
        Self {
            command,
            located,
            runner,
            topology: (),
        }
    }
}

impl<'a, Topo> LabRun<'a, Topo> {
    fn project(&self) -> &str {
        self.located.project().unwrap_or(lab::PROJECT)
    }

    fn finished(&self, step: &str, program: &str, result: std::io::Result<i32>) -> Result<(), i32> {
        match result {
            Ok(0) => Ok(()),
            Ok(code) => {
                eprintln!("nobs: lab {}: {step} failed (exit {code})", self.command);
                Err(code)
            }
            Err(error) => {
                eprintln!(
                    "nobs: lab {}: {step} failed: cannot run {program}: {error}",
                    self.command
                );
                Err(1)
            }
        }
    }

    fn step(&self, program: &str, args: &[OsString], step: &str) -> Result<(), i32> {
        self.finished(step, program, self.runner.run(program, args))
    }

    fn answer<T>(
        &self,
        step: &str,
        program: &str,
        args: &[OsString],
        read: fn(&str) -> Result<T, String>,
    ) -> Result<T, i32> {
        let mut stdout = String::new();
        let result = self.runner.output(program, args).map(|output| {
            stdout = output.stdout;
            output.code
        });
        self.finished(step, program, result)?;
        read(&stdout).map_err(|error| {
            eprintln!(
                "nobs: lab {}: cannot read {step} output: {error}",
                self.command
            );
            1
        })
    }

    fn list(&self, args: &[OsString], what: &str) -> Result<Vec<String>, i32> {
        let reason = match self.runner.output(Compose::PROGRAM, args) {
            Ok(output) if output.code == 0 => {
                return Ok(output
                    .stdout
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(str::to_string)
                    .collect())
            }
            Ok(output) => format!("exit {}", output.code),
            Err(error) => format!("cannot run {}: {error}", Compose::PROGRAM),
        };
        eprintln!("nobs: lab {}: cannot list {what}: {reason}", self.command);
        Err(1)
    }

    fn containers(&self, filter: Option<&str>, what: &str) -> Result<Vec<String>, i32> {
        let mut args = os_strings(&["ps", "-a"]);
        if let Some(filter) = filter {
            args.extend(os_strings(&["--filter", filter]));
        }
        args.extend(os_strings(&["--format", "{{.Names}}"]));
        self.list(&args, what)
    }

    fn wait(
        &self,
        limit: Duration,
        poll: impl FnMut() -> Result<Vec<String>, i32>,
    ) -> Result<(), i32> {
        match lab::wait_ready(poll, limit, std::thread::sleep, Instant::now) {
            Ok(elapsed) => {
                println!("lab {}: ready after {}s", self.command, elapsed.as_secs());
                Ok(())
            }
            Err(WaitError::Failed(code)) => Err(code),
            Err(WaitError::NotReady(waiting)) => {
                eprintln!(
                    "nobs: lab {}: not ready after {}s: {}",
                    self.command,
                    limit.as_secs(),
                    waiting.join(", ")
                );
                Err(1)
            }
        }
    }

    fn wait_for_services(
        &self,
        compose: &Compose,
        names: &[String],
        limit: Duration,
    ) -> Result<(), i32> {
        let args = [compose.ps_args(&[]), os_strings(&["--format", "json"])].concat();
        let mut announced = false;
        let poll = || -> Result<Vec<String>, i32> {
            let listed = self.answer("compose ps", Compose::PROGRAM, &args, lab::services)?;
            if !announced {
                announced = true;
                let count = if names.is_empty() {
                    listed.len()
                } else {
                    names.len()
                };
                println!(
                    "lab {}: waiting for {} (up to {}s)",
                    self.command,
                    counted(count, "service"),
                    limit.as_secs()
                );
            }
            let kept: Vec<lab::Service> = listed
                .iter()
                .filter(|service| names.is_empty() || names.contains(&service.name))
                .cloned()
                .collect();
            let mut waiting = if names.is_empty() || !kept.is_empty() {
                lab::not_ready(&kept, &[], &[])
            } else {
                Vec::new()
            };
            waiting.extend(
                names
                    .iter()
                    .filter(|name| !listed.iter().any(|service| &service.name == *name))
                    .map(|name| format!("{name} (missing)")),
            );
            Ok(waiting)
        };
        self.wait(limit, poll)
    }

    fn update(&self, services: &[String], scenario: &str, wait: Duration) -> Result<(), i32> {
        let compose = compose_in(self.located, Some(scenario));
        let names = service_names(services);
        println!("lab update: removing {names} (project {})", self.project());
        self.step(
            Compose::PROGRAM,
            &compose.rm_args(services, true, true),
            "compose rm",
        )?;
        println!("lab update: starting {names}");
        self.step(
            Compose::PROGRAM,
            &compose.start_args(services),
            "compose up",
        )?;
        if !wait.is_zero() {
            self.wait_for_services(&compose, services, wait)?;
        }
        println!("lab updated: scenario {scenario}");
        Ok(())
    }

    fn rebuild(&self, services: &[String], scenario: &str, wait: Duration) -> Result<(), i32> {
        let compose = compose_in(self.located, Some(scenario));
        let names = service_names(services);
        println!("lab rebuild: stopping {names}");
        self.step(
            Compose::PROGRAM,
            &compose.stop_args(services),
            "compose stop",
        )?;
        println!("lab rebuild: building {names}");
        self.finished(
            "compose build",
            Compose::PROGRAM,
            build_folded(self.runner, &compose.build_args(services)),
        )?;
        println!("lab rebuild: starting {names}");
        self.step(
            Compose::PROGRAM,
            &compose.start_args(services),
            "compose up",
        )?;
        if !wait.is_zero() {
            self.wait_for_services(&compose, services, wait)?;
        }
        println!("lab rebuilt: scenario {scenario}");
        Ok(())
    }
}

impl<'a> LabRun<'a, Topology> {
    fn node_containers(&self) -> Result<Vec<String>, i32> {
        lab::node_containers(&self.topology.text)
            .map_err(|error| unreadable_topology(self.topology.containerlab.topology(), error))
    }

    fn refuse_missing_images(&self) -> Result<(), i32> {
        let images = lab::node_images(&self.topology.text, |name| std::env::var(name).ok())
            .map_err(|error| unreadable_topology(self.topology.containerlab.topology(), error))?;
        let mut missing = Vec::new();
        for entry in images {
            let args = os_strings(&["image", "inspect", "--format", "{{.Id}}", &entry.image]);
            match self.runner.output(Compose::PROGRAM, &args) {
                Ok(output) if output.code == 0 => {}
                Ok(_) => missing.push(entry),
                Err(error) => {
                    eprintln!("nobs: lab {}: cannot run docker: {error}", self.command);
                    return Err(1);
                }
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        for entry in &missing {
            let nodes = format!(
                "{} {}",
                noun(entry.nodes.len(), "node"),
                entry.nodes.join(", ")
            );
            eprintln!(
                "nobs: lab {}: image {} of {nodes} is not present",
                self.command, entry.image
            );
            let import = |target: &str| {
                eprintln!(
                    "  Arista cEOS is not on a registry: download cEOS64-lab-<version>.tar.xz (x86_64) or cEOSarm-lab-<version>.tar.xz (arm64, the file for clab) from arista.com (an account is needed), then run: docker import <file> {target}"
                )
            };
            match (
                lab::platform(&entry.kind) == Some(lab::Platform::Ceos),
                &entry.variable,
            ) {
                (true, Some(name)) => match std::env::var(name) {
                    Ok(value) if !value.is_empty() => import(&entry.image),
                    _ => {
                        import("ceos:<version>");
                        eprintln!("  then set {name}=ceos:<version>");
                    }
                },
                (true, None) => import(&entry.image),
                (false, variable) => {
                    eprintln!("  pull it with: docker pull {}", entry.image);
                    if let Some(name) = variable {
                        eprintln!("  or set {name} to an image that is present");
                    }
                }
            }
        }
        Err(1)
    }

    fn refuse_clashes(&self, nodes: &[String], scenario: &str) -> Result<(), i32> {
        let present = self.containers(None, "containers")?;
        let clashing: Vec<&str> = nodes
            .iter()
            .filter(|node| present.contains(node))
            .map(String::as_str)
            .collect();
        if !clashing.is_empty() {
            eprintln!(
                "nobs: lab {}: node containers already exist ({}); run nobs lab destroy first",
                self.command,
                clashing.join(", ")
            );
            return Err(1);
        }
        let project = self.project();
        let label = format!("label=com.docker.compose.project={project}");
        let held = self.containers(Some(&label), &format!("containers of project {project}"))?;
        if !held.is_empty() {
            eprintln!(
                "nobs: lab {}: project {project} already has containers ({}); run nobs lab destroy -s {scenario} first, or nobs lab purge",
                self.command,
                held.join(", ")
            );
            return Err(1);
        }
        Ok(())
    }

    fn network_exists(&self, network: &str) -> Result<bool, i32> {
        let mut args = network_args(NetworkAction::Ls, None, None, None);
        args.extend(os_strings(&["--format", "{{.Name}}"]));
        Ok(self
            .list(&args, "networks")?
            .iter()
            .any(|name| name == network))
    }

    fn remove_network(&self, network: &str) -> Result<(), i32> {
        if !self.network_exists(network)? {
            return Ok(());
        }
        let attached = self.containers(
            Some(&format!("network={network}")),
            &format!("containers of network {network}"),
        )?;
        if !attached.is_empty() {
            println!(
                "lab {}: network {network} is still in use, kept",
                self.command
            );
            return Ok(());
        }
        println!("lab {}: removing network {network}", self.command);
        let result = self
            .runner
            .output(
                Compose::PROGRAM,
                &network_args(NetworkAction::Rm, Some(network), None, None),
            )
            .map(|output| output.code);
        self.finished("network rm", Compose::PROGRAM, result)
    }

    fn deploy(
        &self,
        scenario: &str,
        network: &str,
        subnet: &str,
        wait: Duration,
    ) -> Result<(), i32> {
        let nodes = self.node_containers()?;
        self.refuse_clashes(&nodes, scenario)?;
        self.refuse_missing_images()?;
        self.start(&nodes, scenario, network, subnet, wait)
    }

    fn prepare(
        &mut self,
        scenario: &str,
        network: &str,
        subnet: &str,
        wait: Duration,
    ) -> Result<(), i32> {
        let nodes = self.node_containers()?;
        self.containers(None, "containers")?;
        self.refuse_missing_images()?;
        println!("lab prepare: scenario {scenario}");
        self.command = "purge";
        self.purge(network)?;
        self.command = "deploy";
        self.refuse_clashes(&nodes, scenario)?;
        self.start(&nodes, scenario, network, subnet, wait)?;
        println!("lab prepared: scenario {scenario}");
        Ok(())
    }

    fn start(
        &self,
        nodes: &[String],
        scenario: &str,
        network: &str,
        subnet: &str,
        wait: Duration,
    ) -> Result<(), i32> {
        if self.network_exists(network)? {
            println!("lab deploy: network {network} exists, kept");
        } else {
            println!("lab deploy: creating network {network} ({subnet})");
            let args = network_args(
                NetworkAction::Create,
                Some(network),
                Some("bridge"),
                Some(subnet),
            );
            self.step(Compose::PROGRAM, &args, "network create")?;
        }
        println!(
            "lab deploy: deploying topology {}",
            self.topology.containerlab.topology().display()
        );
        self.step(
            self.topology.containerlab.program(),
            &self.topology.containerlab.deploy_args(),
            "containerlab deploy",
        )?;
        let compose = compose_in(self.located, Some(scenario));
        println!(
            "lab deploy: starting {scenario} (project {})",
            self.project()
        );
        self.step(Compose::PROGRAM, &compose.start_args(&[]), "compose up")?;
        if !wait.is_zero() {
            self.wait_until_ready(&compose, nodes, wait)?;
        }
        println!("lab deployed: scenario {scenario}");
        Ok(())
    }

    fn wait_until_ready(
        &self,
        compose: &Compose,
        nodes: &[String],
        limit: Duration,
    ) -> Result<(), i32> {
        let services_args = [compose.ps_args(&[]), os_strings(&["--format", "json"])].concat();
        let nodes_args = [
            self.topology.containerlab.inspect_args(),
            os_strings(&["--format", "json"]),
        ]
        .concat();
        let mut announced = false;
        let poll = || -> Result<Vec<String>, i32> {
            let services = self.answer(
                "compose ps",
                Compose::PROGRAM,
                &services_args,
                lab::services,
            )?;
            let found = self.answer(
                "containerlab inspect",
                self.topology.containerlab.program(),
                &nodes_args,
                lab::nodes,
            )?;
            if !announced {
                announced = true;
                println!(
                    "lab deploy: waiting for {} and {} (up to {}s)",
                    counted(services.len(), "service"),
                    counted(nodes.len(), "node"),
                    limit.as_secs()
                );
            }
            Ok(lab::not_ready(&services, &found, nodes))
        };
        self.wait(limit, poll)
    }

    fn destroy(&self, scenario: &str, network: &str) -> Result<(), i32> {
        let compose = compose_in(self.located, Some(scenario));
        println!(
            "lab destroy: stopping {scenario} (project {})",
            self.project()
        );
        self.step(
            Compose::PROGRAM,
            &compose.destroy_args(&[], true),
            "compose down",
        )?;
        println!(
            "lab destroy: destroying topology {}",
            self.topology.containerlab.topology().display()
        );
        self.step(
            self.topology.containerlab.program(),
            &self.topology.containerlab.destroy_args(),
            "containerlab destroy",
        )?;
        self.remove_network(network)?;
        println!("lab destroyed: scenario {scenario}");
        Ok(())
    }

    fn purge(&self, network: &str) -> Result<(), i32> {
        let nodes = self.node_containers()?;
        let scenarios = lab::scenarios(&self.located.dir).map_err(|error| {
            eprintln!("nobs: lab {}: cannot list scenarios: {error}", self.command);
            1
        })?;
        let mut results = Vec::new();
        for scenario in &scenarios {
            println!("lab purge: {scenario}");
            let compose = compose_in(self.located, Some(scenario));
            results.push(self.step(
                Compose::PROGRAM,
                &compose.destroy_args(&[], true),
                "compose down",
            ));
        }
        results.push(self.purge_nodes(&nodes));
        match results.into_iter().find_map(Result::err) {
            Some(code) => Err(code),
            None => {
                self.remove_network(network)?;
                println!("lab purged: {}", counted(scenarios.len(), "scenario"));
                Ok(())
            }
        }
    }

    fn purge_nodes(&self, nodes: &[String]) -> Result<(), i32> {
        let present = self.containers(None, "containers")?;
        if !nodes.iter().any(|node| present.contains(node)) {
            println!("lab purge: no lab nodes to destroy");
            return Ok(());
        }
        println!(
            "lab purge: destroying topology {}",
            self.topology.containerlab.topology().display()
        );
        self.step(
            self.topology.containerlab.program(),
            &self.topology.containerlab.destroy_args(),
            "containerlab destroy",
        )
    }

    fn show(&self, scenario: &str) -> Result<(), i32> {
        let compose = compose_in(self.located, Some(scenario));
        self.step(Compose::PROGRAM, &compose.ps_args(&[]), "compose ps")?;
        self.step(
            self.topology.containerlab.program(),
            &self.topology.containerlab.inspect_args(),
            "containerlab inspect",
        )
    }
}

fn remove_blank_variables(names: &[&str]) {
    for name in names {
        if std::env::var_os(name).is_some_and(|value| value.to_string_lossy().trim().is_empty()) {
            std::env::remove_var(name);
        }
    }
}

fn given(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

fn urls(flags: StatusFlags, lookup: impl Fn(&str) -> Option<String>) -> Urls {
    let from = Urls::from_lookup(&[&lookup]);
    Urls {
        grafana: given(flags.grafana_url).unwrap_or(from.grafana),
        prometheus: flags.metrics.address(&[&lookup]),
        loki: flags.logs.address(&[&lookup]),
        alertmanager: flags.alerts.address(&[&lookup]),
        infrahub: flags.sot.address(&[&lookup]),
        prefect: flags.flows.address(&[&lookup]),
        sonda: given(flags.sonda_url).unwrap_or(from.sonda),
        set: from.set,
    }
}

fn label_filter(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .map(|(key, value)| (key.trim().to_string(), value.trim().to_string()))
        .ok_or_else(|| format!("--label must be key=value (got '{text}')"))
}

fn seconds_of(moment: SystemTime) -> i64 {
    moment
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

fn now_seconds() -> i64 {
    seconds_of(SystemTime::now())
}

fn run_alerts(flags: AlertsFlags, names: &Names) -> i32 {
    let filters: Result<BTreeMap<_, _>, _> =
        flags.label.iter().map(|text| label_filter(text)).collect();
    let filters = match filters {
        Ok(filters) => filters,
        Err(message) => {
            eprintln!("nobs: {message}");
            return 2;
        }
    };
    let process = |name: &str| std::env::var(name).ok();
    let client = Alertmanager::new(flags.alerts.address(&[&process]));
    let alerts = match client.alerts(
        flags.silenced || !flags.no_silenced,
        flags.inhibited || !flags.no_inhibited,
    ) {
        Ok(alerts) => alerts,
        Err(error) => {
            eprintln!("nobs: {error}");
            return 1;
        }
    };
    let kept: Vec<Alert> = alerts
        .into_iter()
        .filter(|alert| {
            filters
                .iter()
                .all(|(key, value)| alert.labels.get(key) == Some(value))
        })
        .collect();
    let table = alerts_table(&kept, names, now_seconds(), styled::stdout_paint());
    if kept.is_empty() {
        println!("{table}\nNo alerts match.");
    } else {
        println!("{table}");
    }
    0
}

fn run_silences(flags: SilencesFlags) -> i32 {
    let process = |name: &str| std::env::var(name).ok();
    let client = Alertmanager::new(flags.alerts.address(&[&process]));
    let silences = match client.silences() {
        Ok(silences) => silences,
        Err(error) => {
            eprintln!("nobs: {error}");
            return 1;
        }
    };
    let shown: Vec<Silence> = silences
        .into_iter()
        .filter(|silence| flags.show_expired || silence.state != "expired")
        .collect();
    if shown.is_empty() {
        let states = if flags.show_expired {
            "(any state)"
        } else {
            "active or pending"
        };
        println!(
            "No silences {states} in Alertmanager at {}.",
            status::without_login(client.url())
        );
    } else {
        println!(
            "{}",
            silences_table(&shown, now_seconds(), styled::stdout_paint())
        );
    }
    0
}

fn print_line(line: Option<String>) {
    if let Some(line) = line.filter(|_| VERBOSE.load(Ordering::Relaxed)) {
        println!("{line}");
    }
}

fn or_report<T>(result: Result<T, String>) -> Option<T> {
    result.map_err(|error| eprintln!("nobs: {error}")).ok()
}

fn connected(address: Option<&str>, token: Option<&str>) -> Option<Infrahub> {
    let (line, client) = connect(address, token, &|name| std::env::var(name).ok());
    print_line(line);
    or_report(client)
}

fn opened(
    located: &Located,
    address: Option<&str>,
    token: Option<&str>,
    kind: Option<&str>,
) -> Option<Box<dyn SourceOfTruth>> {
    let (line, source) = sot::open(
        &located.environment(),
        &located.dir,
        address,
        token,
        kind,
        &|name| std::env::var(name).ok(),
    );
    print_line(line);
    or_report(source)
}

fn infrahub_failed(error: impl std::fmt::Display) -> i32 {
    eprintln!("nobs: {error}");
    1
}

fn not_found(file: &Path, label: &str) -> String {
    format!("{label} file not found: {}", file.display())
}

fn is_missing(file: &Path, label: &str) -> bool {
    let missing = !file.is_file();
    if missing {
        eprintln!("nobs: {}", not_found(file, label));
    }
    missing
}

fn read_text<T>(
    file: &Path,
    label: &str,
    parse: fn(&str) -> Result<T, String>,
) -> Result<T, String> {
    if !file.is_file() {
        return Err(not_found(file, label));
    }
    fs::read_to_string(file)
        .map_err(|error| error.to_string())
        .and_then(|text| parse(&text))
        .map_err(|reason| format!("cannot read {}: {reason}", file.display()))
}

fn read_input<T>(file: &Path, label: &str, parse: fn(&str) -> Result<T, String>) -> Option<T> {
    match read_text(file, label, parse) {
        Ok(value) => Some(value),
        Err(text) => {
            eprintln!("nobs: {text}");
            None
        }
    }
}

fn apply_schema(
    file: &Path,
    load: impl FnOnce() -> Result<bool, sot::Error>,
    say: &mut dyn FnMut(String),
) -> Result<(), String> {
    say(format!("Applying schema {}", file.display()));
    load().map_err(|error| error.to_string())?;
    say("Schema applied".to_string());
    Ok(())
}

fn local_or_remote(infrahub: &Infrahub, remote: bool) -> Result<(), String> {
    if !remote && !is_local_address(infrahub.address()) {
        return Err(format!(
            "refusing to load into {}, which is not a local address; give --remote to load anyway",
            status::without_login(infrahub.address())
        ));
    }
    Ok(())
}

fn load_into_infrahub(
    infrahub: &Infrahub,
    schema_file: Option<&Path>,
    lab_file: &Path,
    remote: bool,
    say: &mut dyn FnMut(String),
) -> Result<Seed, String> {
    local_or_remote(infrahub, remote)?;
    let schema = schema_file
        .map(|file| read_text(file, "schema", read_schema).map(|schema| (file, schema)))
        .transpose()?;
    let lab = read_text(lab_file, "lab_vars", lab_vars::read)?;
    if let Some((file, schema)) = &schema {
        apply_schema(file, || infrahub.load_schema(schema), say)?;
    }
    say(format!(
        "Loading {} into Infrahub at {}",
        lab_file.display(),
        status::without_login(infrahub.address())
    ));
    infrahub
        .wait_for_kinds(&KINDS, KIND_WAIT)
        .map_err(|error| error.to_string())?;
    infrahub
        .seed(&lab, &mut |name, created| {
            let done = if created { "created" } else { "updated" };
            say(format!("device {name} {done}"));
        })
        .map_err(|error| error.to_string())
}

fn devices_seeded(seed: &Seed) -> u32 {
    seed.rows
        .first()
        .map_or(0, |(_, created, updated)| created + updated)
}

fn run_load_infrahub(flags: LoadInfrahubFlags, located: &Located) -> i32 {
    let Some(infrahub) = connected(
        flags.infrahub.sot.given().as_deref(),
        flags.infrahub.token.as_deref(),
    ) else {
        return 1;
    };
    let schema_file = if flags.skip_schema {
        None
    } else {
        match schema_file(
            located,
            flags.schema.as_ref(),
            or_on_the_command_line("sot load"),
        ) {
            Ok(file) => Some(file),
            Err(error) => return infrahub_failed(error),
        }
    };
    let lab_file = lab_vars_file(located, flags.lab_vars);
    let seed = load_into_infrahub(
        &infrahub,
        schema_file.as_deref(),
        &lab_file,
        flags.remote,
        &mut |line| println!("{line}"),
    );
    let seed = match seed {
        Ok(seed) => seed,
        Err(error) => return infrahub_failed(error),
    };
    let done = format!(
        "Done: {} across {}. Open Infrahub at {}.",
        counted(seed_nodes(&seed), "node"),
        counted(seed.rows.len(), "type"),
        status::without_login(infrahub.address())
    );
    println!("{}", seed_table(&seed, &done, styled::stdout_paint()));
    if devices_seeded(&seed) == 0 {
        eprintln!(
            "nobs: no devices found in {}: is --lab-vars the right file?",
            lab_file.display()
        );
    }
    0
}

fn seed_table(seed: &Seed, done: &str, paint: Option<Paint>) -> String {
    let header = ["Node type", "Created", "Updated", "Total"].map(String::from);
    let mut lines = vec![header];
    lines.extend(seed.rows.iter().map(|(kind, created, updated)| {
        [
            kind.clone(),
            created.to_string(),
            updated.to_string(),
            (u64::from(*created) + u64::from(*updated)).to_string(),
        ]
    }));
    let nodes = counted(seed_nodes(seed), "node");
    let frame = Frame {
        title: &["sot load", &nodes],
        header: true,
        states: &[],
        links: &[],
        closing: paint.is_some().then(|| done.to_string()),
    };
    let table = styled::table(paint, frame, &lines);
    match paint {
        Some(_) => table,
        None => format!("{table}\n{done}"),
    }
}

fn seed_nodes(seed: &Seed) -> u64 {
    seed.rows
        .iter()
        .map(|(_, created, updated)| u64::from(*created) + u64::from(*updated))
        .sum()
}

fn run_schema_load(file: &Path, remote: bool, flags: InfrahubFlags) -> i32 {
    let (line, client) = connect(
        flags.sot.given().as_deref(),
        flags.token.as_deref(),
        &|name| std::env::var(name).ok(),
    );
    print_line(line);
    if is_missing(file, "schema") {
        return 1;
    }
    let Some(infrahub) = or_report(client) else {
        return 1;
    };
    if let Err(error) = local_or_remote(&infrahub, remote) {
        return infrahub_failed(error);
    }
    let Some(schema) = read_input(file, "schema", read_schema) else {
        return 1;
    };
    match apply_schema(file, || infrahub.load_schema(&schema), &mut |line| {
        println!("{line}")
    }) {
        Ok(()) => 0,
        Err(error) => infrahub_failed(error),
    }
}

fn event_addresses(lookup: impl Fn(&str) -> Option<String>) -> (String, String) {
    let server = given(lookup("SONDA_SERVER_URL")).unwrap_or_else(|| Urls::defaults().sonda);
    let sink = given(lookup("SONDA_LOKI_SINK_URL")).unwrap_or_else(|| LOKI_SINK.to_string());
    (server, sink)
}

fn clear_or_set_maintenance(
    source: &dyn SourceOfTruth,
    sonda: &Sonda,
    sink: &str,
    trigger: &str,
    device: &str,
    state: bool,
    say: &mut dyn FnMut(String),
) -> Result<Maintenance, String> {
    let saved = source
        .set_maintenance(device, state)
        .map_err(|error| error.to_string())?;
    say(format!(
        "{device}.maintenance: {} → {state}",
        saved.previous
    ));
    let body = annotation(device, state, sink, trigger);
    let posted = match sonda.event(body.as_bytes()) {
        Ok(reply) if reply.status >= 400 => {
            Err(format!("sonda answered {}: {}", reply.status, reply.body))
        }
        other => other.map(|_| ()),
    };
    posted.map_err(|error| format!("sonda /events post failed: {error}"))?;
    Ok(saved)
}

fn run_maintenance(flags: MaintenanceFlags, located: &Located) -> i32 {
    let state = flags.state || !flags.clear;
    let Some(source) = opened(
        located,
        flags.infrahub.sot.given().as_deref(),
        flags.infrahub.token.as_deref(),
        Some(&flags.kind),
    ) else {
        return 1;
    };
    let (server, sink) = event_addresses(|name| std::env::var(name).ok());
    let key = given(std::env::var("SONDA_API_KEY").ok());
    let sonda = Sonda::new(server).api_key(key);
    let trigger = located.environment().trigger_source();
    update_maintenance(&*source, &sonda, &sink, trigger, &flags.device, state)
}

fn run_devices(flags: DevicesFlags, located: &Located) -> i32 {
    let Some(source) = opened(
        located,
        flags.sot.given().as_deref(),
        flags.token.as_deref(),
        None,
    ) else {
        return 1;
    };
    match source.devices() {
        Ok(devices) => {
            println!("{}", devices_table(&devices, styled::stdout_paint()));
            if located.environment().sot.backend == Backend::NoFile {
                println!("{}", sot::NO_FILE);
            }
            0
        }
        Err(error) => infrahub_failed(error),
    }
}

fn devices_table(devices: &[Device], paint: Option<Paint>) -> String {
    let text = |value: &Option<String>| value.clone().unwrap_or_else(|| DASH.to_string());
    let mut lines = vec![["NAME", "KIND", "SITE", "ROLE", "MAINT"].map(String::from)];
    lines.extend(devices.iter().map(|device| {
        [
            device.name.clone(),
            text(&device.kind),
            text(&device.site),
            text(&device.role),
            if device.maintenance { "yes" } else { "no" }.to_string(),
        ]
    }));
    let frame = Frame {
        title: &["devices"],
        header: true,
        states: &[],
        links: &[],
        closing: None,
    };
    styled::table(paint, frame, &lines)
}

fn update_maintenance(
    source: &dyn SourceOfTruth,
    sonda: &Sonda,
    sink: &str,
    trigger: &str,
    device: &str,
    state: bool,
) -> i32 {
    if let Err(error) =
        clear_or_set_maintenance(source, sonda, sink, trigger, device, state, &mut |line| {
            println!("{line}")
        })
    {
        eprintln!("nobs: {error}");
        return 1;
    }
    if state {
        println!("The next alert for this device will be SKIPPED by the policy.");
    } else {
        println!("The next alert for this device will be evaluated normally.");
    }
    0
}

fn service_address(
    flag: Option<String>,
    (variable, default): (&str, &str),
    lookup: impl Fn(&str) -> Option<String>,
) -> String {
    given(flag)
        .or_else(|| given(lookup(variable)))
        .unwrap_or_else(|| default.to_string())
}

fn run_rca(flags: RcaFlags, located: &Located) -> i32 {
    let device = given(flags.device);
    let peer = given(flags.peer);
    let mut query = loki::rca_selector(device.as_deref());
    if let Some(peer) = &peer {
        query.pop();
        query.push_str(&format!(r#", peer_address="{peer}"}}"#));
    }
    let process = |name: &str| std::env::var(name).ok();
    let client = Loki::new(flags.logs.address(&[&process]));
    let lines = match client.query_range(&query, flags.minutes, flags.last, SystemTime::now()) {
        Ok(lines) => lines,
        Err(error) => {
            let reason = match error {
                loki::Error::Reach { reason, .. } => reason,
                other => other.to_string(),
            };
            eprintln!(
                "nobs: Failed to query the logs service at {}: {reason}",
                status::without_login(client.url())
            );
            return 1;
        }
    };
    if lines.is_empty() {
        let scope = match (&device, &peer) {
            (Some(device), Some(peer)) => format!("device={device} peer={peer}"),
            (Some(device), None) => format!("device={device}"),
            (None, Some(peer)) => format!("peer={peer}"),
            (None, None) => "any device/peer".to_string(),
        };
        println!(
            "No AI RCA records found in the last {}m for {scope}. If you haven't enabled it yet, set ENABLE_AI_RCA=true in {}/.env and re-run `nobs up`.",
            flags.minutes,
            located.dir.display()
        );
        return 0;
    }
    println!();
    for (number, line) in (1..).zip(&lines) {
        match rca_record(&line.text) {
            Some(record) => println!(
                "{}  device={}  peer={}\n{}\n",
                record.timestamp, record.device, record.peer, record.message
            ),
            None => println!("(skipping unparseable record #{number})"),
        }
    }
    0
}

fn read_metrics(
    client: &Prometheus,
    names: &Names,
    device: &str,
    peer: &str,
    afi_safi: &str,
    instance: &str,
) -> Metrics {
    let bgp = &names.bgp;
    let labels = format!(
        r#"{{{}="{device}",{}="{peer}",{}="{afi_safi}",{}="{instance}"}}"#,
        names.device, bgp.peer, bgp.family, bgp.instance
    );
    let ask = |metric: &str| client.instant(&format!("{metric}{labels}")).ok().flatten();
    Metrics {
        admin: ask(&bgp.admin),
        oper: ask(&bgp.metric),
        received: ask(&bgp.received_routes),
        sent: ask(&bgp.sent_routes),
        active: ask(&bgp.active_routes),
        suppressed: ask(&bgp.suppressed_routes),
    }
}

fn source_found(named: &str, intent: &Device, session: Option<&Session>) -> String {
    let unknown = |text: &Option<String>| text.clone().unwrap_or_else(|| "?".to_string());
    let row = |label: &str, value: &str| format!("{label:<16}{value}");
    let mut lines = vec![
        format!("Source of truth ({named})"),
        format!(
            "{:<16}{}   site={}  role={}",
            "device",
            intent.name,
            unknown(&intent.site),
            unknown(&intent.role)
        ),
        row("maintenance", &intent.maintenance.to_string()),
        row(
            "intended peer",
            if session.is_some() { "yes" } else { "no" },
        ),
    ];
    if let Some(session) = session {
        let expected = session
            .expected_state
            .as_deref()
            .filter(|text| !text.is_empty());
        lines.push(row("expected state", expected.unwrap_or(DASH)));
        if let Some(reason) = session.reason.as_deref().filter(|text| !text.is_empty()) {
            lines.push(row("reason", reason));
        }
        if let Some(remote_as) = session.remote_as.filter(|number| *number != 0) {
            lines.push(row("remote_as", &remote_as.to_string()));
        }
    }
    lines.join("\n")
}

fn metrics_block(metrics: &Metrics) -> String {
    let rows = [
        (
            "admin_state",
            value_text(metrics.admin, "-1"),
            decode_admin(metrics.admin),
        ),
        (
            "oper_state",
            value_text(metrics.oper, "-1"),
            decode_oper(metrics.oper),
        ),
        (
            "received_routes",
            value_text(metrics.received, "0"),
            DASH.to_string(),
        ),
        (
            "sent_routes",
            value_text(metrics.sent, "0"),
            DASH.to_string(),
        ),
        (
            "active_routes",
            value_text(metrics.active, "0"),
            DASH.to_string(),
        ),
        (
            "suppressed_routes",
            value_text(metrics.suppressed, "0"),
            DASH.to_string(),
        ),
    ];
    let width = rows
        .iter()
        .map(|(_, value, _)| value.chars().count())
        .fold("Value".len(), usize::max);
    let mut lines = vec![[
        "Metric".to_string(),
        format!("{:>width$}", "Value"),
        "Decoded".to_string(),
    ]];
    lines.extend(
        rows.into_iter()
            .map(|(name, value, decoded)| [name.to_string(), format!("{value:>width$}"), decoded]),
    );
    format!(
        "BGP metrics snapshot ({})\n{}",
        status::row(Service::Metrics).tool,
        pad_lines(&lines)
    )
}

fn run_evidence(flags: EvidenceFlags, located: &Located, extras: &Extras) -> i32 {
    let Some(source) = opened(
        located,
        flags.sot.given().as_deref(),
        flags.token.as_deref(),
        None,
    ) else {
        return 1;
    };
    let intent = source.device(&flags.device);
    let process = |name: &str| std::env::var(name).ok();
    let prometheus = Prometheus::new(flags.metrics.address(&[&process]));
    let metrics = read_metrics(
        &prometheus,
        &located.environment().observability.names,
        &flags.device,
        &flags.peer,
        &flags.afi_safi,
        &flags.instance,
    );
    let query = evidence::fill(&extras.evidence_query, &flags.device, &flags.peer);
    let lines = Loki::new(flags.logs.address(&[&process]))
        .query_range(
            &query,
            flags.log_minutes,
            flags.log_limit,
            SystemTime::now(),
        )
        .unwrap_or_default();
    let found = intent.as_ref().ok().and_then(Option::as_ref);
    let session = found.and_then(|found| evidence::session(found, &flags.peer, &flags.afi_safi));
    let named = sot::named(&located.environment().sot.backend);
    let missing = match &intent {
        Ok(_) => format!(
            "device not found in the {} ({named})",
            status::row(Service::Sot).word
        ),
        Err(error) => format!("sot query failed: {error}"),
    };
    let source = match (found, &intent) {
        (Some(found), _) => source_found(&named, found, session),
        (None, Ok(_)) => format!("Source of truth\n{missing}."),
        (None, Err(_)) => format!("Source of truth\n{missing}"),
    };
    let logs_label = status::row(Service::Logs).label();
    let logs = if lines.is_empty() {
        format!("{logs_label}\nNo relevant log lines in the window.")
    } else {
        let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        format!(
            "{logs_label} - last {} relevant line(s)\n{}",
            lines.len(),
            texts.join("\n")
        )
    };
    let (verdict, reason) = evidence::decision(found, session, &metrics, &missing);
    let blocks = [
        source,
        metrics_block(&metrics),
        logs,
        format!("Policy hint\ndecision: {verdict}\nreason  : {reason}"),
    ];
    println!("\n{}", blocks.join("\n\n"));
    0
}

fn recent_runs(prefect: &Prefect, device: &str, peer: &str, now: i64) -> Vec<FlowRun> {
    prefect
        .flow_runs(FLOW_RUN_LIMIT)
        .map(|runs| cycle::select(runs, device, peer, TRIGGER_WINDOW_MINUTES, now))
        .unwrap_or_default()
}

fn poll_until<T>(
    mut clock: impl FnMut() -> i64,
    mut attempt: impl FnMut(i64) -> Option<T>,
    mut pause: impl FnMut(),
) -> Option<T> {
    let mut first = None;
    for _ in 0..TRIGGER_TRIES {
        let now = clock();
        if now - *first.get_or_insert(now) >= TRIGGER_SECONDS {
            return None;
        }
        if let Some(found) = attempt(now) {
            return Some(found);
        }
        pause();
    }
    None
}

fn drive_cycle(
    prefect: &Prefect,
    webhook_url: &str,
    device: &str,
    peer: &str,
    status: &str,
) -> Option<i32> {
    let now = SystemTime::now();
    let seconds = seconds_of(now);
    let baseline = recent_runs(prefect, device, peer, seconds)
        .first()
        .and_then(|run| time::parse_rfc3339(&run.start_time))
        .unwrap_or(seconds);
    if let Err(error) = webhook::post(webhook_url, &webhook::payload(device, peer, status, now)) {
        eprintln!("nobs: could not POST to webhook: {error}");
        return Some(1);
    }
    println!("posted {status} payload for {device} → {peer}; waiting for new flow run …");
    let started = poll_until(
        now_seconds,
        |seconds| {
            let runs = recent_runs(prefect, device, peer, seconds);
            cycle::newer_than(&runs, baseline).map(|run| time::clock(&run.start_time))
        },
        || std::thread::sleep(TRIGGER_PAUSE),
    );
    match started {
        Some(clock) => println!("new flow run started at {clock}"),
        None => println!("no new flow run appeared within 30s; rendering current state anyway."),
    }
    std::thread::sleep(TRIGGER_PAUSE);
    None
}

fn short_id(id: &str) -> String {
    format!("{}…", id.chars().take(12).collect::<String>())
}

fn cycle_alert_lines(alert: &Alert, now: i64) -> String {
    let severity = alert.labels.get("severity").map_or("?", String::as_str);
    let state = match alert.state.as_str() {
        "active" => "firing",
        "unprocessed" => "pending",
        "" => "?",
        other => other,
    };
    let age = if time::parse_rfc3339(&alert.starts_at).is_some() {
        time::age_plain(&alert.starts_at, now)
    } else {
        "?".to_string()
    };
    let silenced = match alert.silenced_by.split_first() {
        None => "(none)".to_string(),
        Some((first, [])) => short_id(first),
        Some((first, more)) => format!("{} (+{} more)", short_id(first), more.len()),
    };
    format!("{ALERTNAME} · {severity} · state={state} · age {age}\nsilencedBy: {silenced}")
}

fn alert_panel(
    alertmanager: &Alertmanager,
    names: &Names,
    device: &str,
    peer: &str,
    now: i64,
) -> String {
    let body = match alertmanager.alerts(true, true) {
        Err(error) => format!("alerts query failed: {error}"),
        Ok(alerts) => {
            let lines: Vec<String> = alerts
                .iter()
                .filter(|alert| {
                    let label = |name: &str| alert.labels.get(name).map(String::as_str);
                    label(&names.device) == Some(device)
                        && label(&names.bgp.peer) == Some(peer)
                        && label("alertname") == Some(ALERTNAME)
                })
                .map(|alert| cycle_alert_lines(alert, now))
                .collect();
            if lines.is_empty() {
                format!("No {ALERTNAME} alert active for {device} → {peer}.")
            } else {
                lines.join("\n")
            }
        }
    };
    format!("\nAlert\n{body}")
}

fn scoped_to(silence: &Silence, names: &Names, device: &str, peer: &str) -> bool {
    let matchers: BTreeMap<&str, &str> = silence
        .matchers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    matchers.get(names.device.as_str()) == Some(&device)
        && matchers.get(names.bgp.peer.as_str()) == Some(&peer)
}

fn peer_silences_table(silences: &[Silence], now: i64) -> String {
    let header = ["ID", "State", "Starts", "Ends", "Remaining"].map(String::from);
    let mut lines = vec![header];
    lines.extend(silences.iter().map(|silence| {
        [
            if silence.id.is_empty() {
                "?".to_string()
            } else {
                short_id(&silence.id)
            },
            if silence.state.is_empty() {
                "?".to_string()
            } else {
                silence.state.clone()
            },
            time::clock(&silence.starts_at),
            time::clock(&silence.ends_at),
            time::remaining_plain(&silence.ends_at, now),
        ]
    }));
    pad_lines(&lines)
}

fn silences_panel(
    alertmanager: &Alertmanager,
    names: &Names,
    device: &str,
    peer: &str,
    now: i64,
) -> String {
    let body = match alertmanager.silences() {
        Err(error) => format!("silences query failed: {error}"),
        Ok(silences) => {
            let mut scoped: Vec<Silence> = silences
                .into_iter()
                .filter(|silence| scoped_to(silence, names, device, peer))
                .collect();
            scoped.sort_by(|first, second| second.starts_at.cmp(&first.starts_at));
            scoped.truncate(SILENCES_SHOWN);
            if scoped.is_empty() {
                format!("No silences scoped to {device} → {peer}.")
            } else {
                peer_silences_table(&scoped, now)
            }
        }
    };
    format!("\nSilences (this peer)\n{body}")
}

fn flow_runs_table(groups: &[Group]) -> String {
    let name = |run: &FlowRun| {
        if run.name.is_empty() {
            "?".to_string()
        } else {
            run.name.clone()
        }
    };
    let header = ["Started", "State", "Flow"].map(String::from);
    let mut lines = vec![header];
    for group in groups {
        lines.push([
            time::clock(&group.run.start_time),
            group.run.state.clone(),
            name(&group.run),
        ]);
        let last = group.children.len().saturating_sub(1);
        for (index, child) in group.children.iter().enumerate() {
            let branch = if index == last { "└─" } else { "├─" };
            lines.push([
                time::clock(&child.start_time),
                child.state.clone(),
                format!("  {branch} {}", name(child)),
            ]);
        }
    }
    pad_lines(&lines)
}

fn flow_runs_panel(prefect: &Prefect, device: &str, peer: &str, minutes: u64, now: i64) -> String {
    let body = match prefect.flow_runs(FLOW_RUN_LIMIT) {
        Err(error) => format!("flows query failed: {error}"),
        Ok(runs) => {
            let selected = cycle::select(runs, device, peer, minutes, now);
            if selected.is_empty() {
                format!("No quarantine_bgp / resolved_bgp runs for {device}:{peer} in the last {minutes}m.")
            } else {
                let mut parents: Vec<String> = Vec::new();
                for parent in selected
                    .iter()
                    .filter_map(|run| run.parent_task_run_id.clone())
                {
                    if !parents.contains(&parent) {
                        parents.push(parent);
                    }
                }
                parents.sort();
                let task_runs = if parents.is_empty() {
                    Vec::new()
                } else {
                    prefect.task_runs(&parents).unwrap_or_default()
                };
                let mut groups = cycle::group(selected, &task_runs);
                groups.truncate(GROUPS_SHOWN);
                flow_runs_table(&groups)
            }
        }
    };
    format!(
        "\n{} - runs of the last {minutes}m\n{body}",
        status::row(Service::Flows).label()
    )
}

fn decision_panel(
    loki: &Loki,
    workflow_label: &str,
    device: &str,
    peer: &str,
    minutes: u64,
    now: SystemTime,
) -> String {
    let query = format!(
        r#"{{source="prefect", workflow="{workflow_label}", device="{device}", peer_address="{peer}", decision=~".+"}} | json"#
    );
    let body = match loki.query_range(&query, minutes, 1, now) {
        Err(error) => format!("logs query failed: {error}"),
        Ok(lines) => match lines.first() {
            None => {
                format!("No decision audit records for {device} → {peer} in the last {minutes}m.")
            }
            Some(line) => match decision_record(&line.text) {
                None => "Could not parse latest decision JSON.".to_string(),
                Some(record) => format!(
                    "{}  decision={}\nreason: {}",
                    time::clock(&record.timestamp),
                    record.decision,
                    record.message
                ),
            },
        },
    };
    format!("\nMost recent decision\n{body}")
}

fn run_cycle(flags: CycleFlags, located: &Located) -> i32 {
    let CycleFlags {
        device,
        peer,
        trigger,
        status,
        minutes,
        alerts,
        logs,
        flows,
        webhook_url,
    } = flags;
    let lookup = |name: &str| std::env::var(name).ok();
    let prefect = Prefect::new(flows.address(&[&lookup]));
    if trigger {
        let webhook_url = service_address(webhook_url, WEBHOOK_ADDRESS, lookup);
        if let Some(code) = drive_cycle(&prefect, &webhook_url, &device, &peer, &status) {
            return code;
        }
    }
    let alertmanager = Alertmanager::new(alerts.address(&[&lookup]));
    let loki = Loki::new(logs.address(&[&lookup]));
    let now = SystemTime::now();
    let seconds = seconds_of(now);
    let names = located.environment().observability.names;
    println!(
        "{}",
        alert_panel(&alertmanager, &names, &device, &peer, seconds)
    );
    println!(
        "{}",
        silences_panel(&alertmanager, &names, &device, &peer, seconds)
    );
    println!(
        "{}",
        flow_runs_panel(&prefect, &device, &peer, minutes, seconds)
    );
    println!(
        "{}",
        decision_panel(
            &loki,
            &located.environment().workflow_label(),
            &device,
            &peer,
            minutes,
            now
        )
    );
    if !trigger {
        println!(
            "\n  To drive a fresh cycle (without waiting for the repeat interval of the alerts):\n    nobs workshop cycle {device} {peer} --trigger"
        );
    }
    0
}

fn default_summary(labels: &BTreeMap<String, String>, names: &Names) -> String {
    let label = |name: &str| labels.get(name).map_or("?", String::as_str);
    match labels.get("alertname").map_or("", String::as_str) {
        ALERTNAME => format!(
            "BGP peer {} not reaching Established",
            label(&names.bgp.peer)
        ),
        "PeerInterfaceFlapping" => {
            format!("interface {} flapping above threshold", label("interface"))
        }
        name => format!("alert {name} firing"),
    }
}

fn utc_clock() -> String {
    let seconds = now_seconds().rem_euclid(86400);
    format!("{:02}:{:02}", seconds / 3600, seconds % 3600 / 60)
}

fn run_page(flags: PageFlags, located: &Located) -> i32 {
    let process = |name: &str| std::env::var(name).ok();
    let alertmanager = Alertmanager::new(flags.alerts.address(&[&process]));
    let alerts = match alertmanager.alerts(true, true) {
        Ok(alerts) => alerts,
        Err(error) => {
            eprintln!(
                "nobs: {} fetch failed: {error}",
                status::row(Service::Alerts).label()
            );
            return 1;
        }
    };
    let names = located.environment().observability.names;
    let filters = [
        ("alertname", &flags.alert),
        (names.device.as_str(), &flags.device),
        (names.bgp.peer.as_str(), &flags.peer),
    ];
    let chosen = alerts.iter().find(|alert| {
        alert.state == "active"
            && filters
                .iter()
                .all(|(name, wanted)| wanted.is_empty() || alert.labels.get(*name) == Some(*wanted))
    });
    let Some(alert) = chosen else {
        eprintln!(
            "nobs: no firing alert matched the filters. Run `nobs alerts` to see what's currently firing."
        );
        return 1;
    };
    let label = |name: &str| alert.labels.get(name).map(String::as_str);
    let mut title = label("alertname").unwrap_or("unknown alert").to_string();
    if let Some(device) = label(&names.device).filter(|text| !text.is_empty()) {
        title.push_str(&format!(" on {device}"));
    }
    if let Some(peer) = label(&names.bgp.peer).filter(|text| !text.is_empty()) {
        title.push_str(&format!(" — peer {peer}"));
    }
    let summary = alert
        .annotations
        .get("summary")
        .filter(|text| !text.is_empty())
        .cloned()
        .unwrap_or_else(|| default_summary(&alert.labels, &names));
    let clock = flags
        .now
        .filter(|text| !text.is_empty())
        .unwrap_or_else(utc_clock);
    println!(
        "on-call\nPAGED {clock}\n{title}\n{summary}\nfiring for: {}\nseverity: {}\n\nYou're awake. The dashboard is your only friend.\n\n  Confirm the alert: nobs alerts\n  Open the runbook:  {}/guides/",
        time::age_rough(&alert.starts_at, now_seconds()),
        label("severity").unwrap_or("unknown"),
        located.dir.display()
    );
    0
}

fn print_panel(title: &str, body: &str) {
    println!("\n{title}\n{body}");
}

fn pause(auto: bool) -> bool {
    if auto {
        std::thread::sleep(AUTO_PAUSE);
        return true;
    }
    print!("\n  [Enter to continue, Ctrl-C to bail] ");
    let _ = std::io::stdout().flush();
    matches!(std::io::stdin().read_line(&mut String::new()), Ok(read) if read > 0)
}

fn stack_ready(prometheus: &str, loki: &str, alertmanager: &str, infrahub: &str) -> bool {
    print_panel("Pre-flight", "Checking the environment is reachable...");
    for (service, base) in [
        (Service::Metrics, prometheus),
        (Service::Logs, loki),
        (Service::Alerts, alertmanager),
    ] {
        let row = status::row(service);
        let url = format!("{}{}", base.trim_end_matches('/'), row.health);
        let ready = http::get(&url, status::TIMEOUT).is_ok_and(|reply| {
            reply.status < 400
                || (service == Service::Logs
                    && reply.status == 503
                    && reply.body.contains("Ingester not ready"))
        });
        if !ready {
            eprintln!(
                "nobs: {} NOT reachable at {} - bring the environment up first (nobs up)",
                row.label(),
                status::without_login(&url)
            );
            return false;
        }
        println!("{} reachable", row.label());
    }
    let sot = status::row(Service::Sot).label();
    let healthy = ["/api/healthcheck", "/health"].iter().any(|path| {
        http::get(&format!("{infrahub}{path}"), status::TIMEOUT)
            .is_ok_and(|reply| reply.status < 400)
    });
    if healthy {
        println!("{sot} reachable");
    } else {
        eprintln!("nobs: {sot} NOT reachable - bring the environment up first (nobs up)");
    }
    healthy
}

fn set_maintenance(source: &dyn SourceOfTruth, device: &str, state: bool) -> Option<i32> {
    match source.set_maintenance(device, state) {
        Ok(_) => println!("{device}.maintenance = {state}"),
        Err(sot::Error::NotFound { .. }) => {
            eprintln!(
                "nobs: could not find {device} in the {} (maintenance toggle skipped)",
                status::row(Service::Sot).label()
            )
        }
        Err(error) => return Some(infrahub_failed(error)),
    }
    None
}

fn run_try_it(flags: TryItFlags, located: &Located) -> i32 {
    let workflow_label = located.environment().workflow_label();
    let lookup = |name: &str| std::env::var(name).ok();
    let prometheus = flags.metrics.address(&[&lookup]);
    let loki_address = flags.logs.address(&[&lookup]);
    let webhook_url = service_address(flags.webhook_url, WEBHOOK_ADDRESS, lookup);
    let alertmanager = flags.alerts.address(&[&lookup]);
    let Some(infrahub) = connected(flags.sot.given().as_deref(), flags.token.as_deref()) else {
        return 1;
    };
    if !stack_ready(
        &prometheus,
        &loki_address,
        &alertmanager,
        infrahub.address(),
    ) || !pause(flags.auto)
    {
        return 1;
    }
    let loki = Loki::new(loki_address);
    let paths = try_it::paths(&workflow_label);
    let mut timed_out = 0;
    for (index, path) in paths.iter().enumerate() {
        print_panel(path.title, path.body);
        if path.maintenance {
            if let Some(code) = set_maintenance(&infrahub, path.device, true) {
                return code;
            }
        }
        let body = webhook::payload_keyed(
            path.device,
            path.peer,
            path.status,
            SystemTime::now(),
            &path.key,
            &path.fingerprint,
        );
        match webhook::post(&webhook_url, &body) {
            Ok(()) => println!(
                "replayed {} payload for {} → {}",
                path.status, path.device, path.peer
            ),
            Err(error) => eprintln!("nobs: could not POST to webhook: {error}"),
        }
        println!("Waiting for: {}", path.label);
        let matched = try_it::wait(
            || try_it::count(&loki, &path.query, SystemTime::now()),
            Duration::from_secs(flags.timeout),
            std::thread::sleep,
            Instant::now,
        );
        match matched {
            Some(found) => println!("{} (Loki match count={found})", path.label),
            None => {
                eprintln!("{} - no Loki match after {}s", path.label, flags.timeout);
                timed_out += 1;
            }
        }
        if path.maintenance {
            println!("Clearing {} maintenance back to false.", path.device);
            if let Some(code) = set_maintenance(&infrahub, path.device, false) {
                return code;
            }
        }
        if index + 1 < paths.len() && !pause(flags.auto) {
            return 1;
        }
    }
    print_panel(
        "Done",
        &format!(
            "All four canonical paths exercised.\nOpen Grafana → Explore → Loki and run:\n  {{workflow=\"{workflow_label}\"}}\nto see the audit trail."
        ),
    );
    if timed_out > 0 {
        eprintln!("nobs: {timed_out} of {} waits timed out", paths.len());
        return 1;
    }
    0
}

fn cascade_client(
    url: Option<String>,
    key: Option<String>,
    lookup: impl Fn(&str) -> Option<String>,
) -> Sonda {
    let default = Urls::defaults().sonda;
    let server = service_address(url, ("SONDA_SERVER_URL", &default), &lookup);
    let key = given(key).or_else(|| given(lookup("SONDA_API_KEY")));
    Sonda::new(server).api_key(key)
}

fn reply_body(result: Result<Reply, String>) -> Result<String, String> {
    match result {
        Ok(reply) if reply.status >= 400 => {
            Err(format!("sonda answered {}: {}", reply.status, reply.body))
        }
        other => other.map(|reply| reply.body),
    }
}

fn follow_scenarios(sonda: &Sonda, ids: &[String], done: &[&str]) {
    cascade::follow(
        ids,
        done,
        |id| reply_body(sonda.show(id)).map(|body| cascade::state(&body)),
        std::thread::sleep,
        |line| println!("{line}"),
        |warning| eprintln!("nobs: {warning}"),
    );
}

fn run_flap_interface(flags: FlapInterfaceFlags, located: &Located) -> i32 {
    let environment = located.environment();
    let FlapInterfaceFlags {
        device,
        interface,
        duration,
        up_duration,
        down_duration,
        cascade_delay,
        no_cascade,
        sonda_url,
        loki_url,
        sonda_api_key,
        follow,
    } = flags;
    if environment.devices.reach_written && environment.devices.reach == Reach::Ssh {
        eprintln!("nobs: flap cannot run in the simulator on {device} (reach = \"ssh\" in nobs.toml); it can run: over SSH");
        return 1;
    }
    let sink = service_address(loki_url, ("SONDA_LOKI_SINK_URL", LOKI_SINK), |name| {
        std::env::var(name).ok()
    });
    let (prefix, title) = (&environment.cascade_prefix(), &environment.title);
    let cycle = cascade::Cycle {
        duration: &duration,
        up: &up_duration,
        down: &down_duration,
        delay: &cascade_delay,
    };
    let interface_body =
        match cascade::interface_cascade(prefix, title, &device, &interface, &cycle, &sink) {
            Ok(body) => body,
            Err(reason) => {
                eprintln!("nobs: {reason}");
                return 1;
            }
        };
    let peers = if no_cascade {
        Vec::new()
    } else {
        let lab_file = located.dir.join("lab_vars.yml");
        let Some(lab) = read_input(&lab_file, "lab_vars", lab_vars::read) else {
            return 1;
        };
        cascade::peers_on_link(&lab, &device, &interface)
    };
    let mut posts = vec![(
        "interface".to_string(),
        cascade::interface_name(prefix, &device, &interface),
        interface_body.to_string(),
    )];
    for peer in &peers {
        let body = match cascade::bgp_cascade(prefix, title, &device, peer, &cycle) {
            Ok(body) => body,
            Err(reason) => {
                eprintln!("nobs: {reason}");
                return 1;
            }
        };
        posts.push((
            format!("bgp {}", peer.address),
            cascade::bgp_name(prefix, &device, &peer.address),
            body.to_string(),
        ));
    }
    if !no_cascade && peers.is_empty() {
        eprintln!(
            "nobs: no healthy BGP peers mapped to {device}:{interface}; running interface flap only."
        );
    }
    let summary = if no_cascade {
        "not flapped".to_string()
    } else if peers.is_empty() {
        "interface only".to_string()
    } else {
        peers
            .iter()
            .map(|peer| peer.address.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let sonda = cascade_client(sonda_url, sonda_api_key, |name| std::env::var(name).ok());
    let url = status::without_login(sonda.url());
    let verbose = VERBOSE.load(Ordering::Relaxed);
    if verbose {
        println!(
            "Posting the flap scenarios for {device}:{interface} (peers: {summary}, duration {duration}, cycle {up_duration} up / {down_duration} down) to {url}/scenarios"
        );
    }
    let mut lines = vec![["FLAP", "SCENARIO_NAME", "ENTRIES"].map(String::from)];
    let mut ids = Vec::new();
    let mut total = 0;
    for (kind, name, body) in &posts {
        let answer = match reply_body(sonda.post_scenario(body.as_bytes())) {
            Ok(answer) => answer,
            Err(error) => {
                eprintln!("nobs: POST {name} failed: {error}");
                return 1;
            }
        };
        let entries = match cascade::created(&answer) {
            Ok((entries, _)) => entries,
            Err(shape) => {
                eprintln!("nobs: unexpected response shape: {shape}");
                return 1;
            }
        };
        let short = entries
            .iter()
            .map(|entry| entry.id.chars().take(8).collect::<String>())
            .collect::<Vec<_>>()
            .join(", ");
        lines.push([
            kind.clone(),
            name.clone(),
            if short.is_empty() {
                DASH.to_string()
            } else {
                short
            },
        ]);
        total += entries.len();
        ids.extend(
            entries
                .into_iter()
                .map(|entry| entry.id)
                .filter(|id| !id.is_empty()),
        );
    }
    if verbose {
        println!("{}", pad_lines(&lines));
    }
    let addresses: Vec<&str> = peers.iter().map(|peer| peer.address.as_str()).collect();
    let flap = SimulatedFlap {
        device: &device,
        interface: &interface,
        down: &down_duration,
        up: &up_duration,
        duration: &duration,
        peers: &addresses,
    };
    println!("{}", flap_story(&flap, styled::stdout_paint()));
    if follow {
        follow_scenarios(&sonda, &ids, &["finished", "stopped"]);
        println!("all flap scenarios finished or stopped; the baseline scenarios run again");
        return 0;
    }
    if verbose {
        println!(
            "registered {total} scenario(s) in {} flap(s); duration {duration}",
            posts.len()
        );
        println!("  The baseline scenarios run again when the flap ends (~{duration}).");
        println!("  See them:   nobs sonda list");
        println!("  Stop early: nobs sonda delete <id>");
    }
    0
}

struct SimulatedFlap<'a> {
    device: &'a str,
    interface: &'a str,
    down: &'a str,
    up: &'a str,
    duration: &'a str,
    peers: &'a [&'a str],
}

fn flap_story(flap: &SimulatedFlap, paint: Option<Paint>) -> String {
    let mut checks = vec![Check {
        name: format!("{} {}", flap.device, flap.interface),
        status: Status::Ok,
        detail: format!(
            "is up for {}, then down for {}, in turn until {} are over, in the simulator",
            flap.up, flap.down, flap.duration
        ),
    }];
    checks.extend(flap.peers.iter().map(|peer| Check {
        name: format!("the session to {peer}"),
        status: Status::Ok,
        detail: "follows".to_string(),
    }));
    let closing = format!("flap started; ends in about {}", flap.duration);
    match paint {
        Some(_) => styled::checks(
            paint,
            &[
                "flap",
                &format!("{} {}", flap.device, flap.interface),
                &counted(flap.peers.len(), "BGP session"),
            ],
            &checks,
            Some(closing),
        ),
        None => checks
            .iter()
            .map(|check| format!("{} {}", check.name, check.detail))
            .chain([closing])
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

const INCIDENT_KIND: &str = "link-failover";

fn run_incident(flags: IncidentFlags) -> i32 {
    if flags.kind != INCIDENT_KIND {
        eprintln!(
            "nobs: unknown kind {}; supported: {INCIDENT_KIND}",
            flags.kind
        );
        return 1;
    }
    let duration = cascade::with_unit(&flags.duration);
    let prom = service_address(
        flags.prom_url,
        ("SONDA_PROM_REMOTE_WRITE_URL", PROM_REMOTE_WRITE),
        |name| std::env::var(name).ok(),
    );
    let body = cascade::link_failover(
        &flags.device,
        &flags.primary_interface,
        &flags.backup_interface,
        &duration,
        &prom,
    );
    let sonda = cascade_client(flags.sonda_url, flags.sonda_api_key, |name| {
        std::env::var(name).ok()
    });
    let url = status::without_login(sonda.url());
    println!(
        "Posting the {} scenarios for {} ({} → {}, duration {duration}) to {url}/scenarios",
        flags.kind, flags.device, flags.primary_interface, flags.backup_interface
    );
    let answer = match reply_body(sonda.post_scenario(body.to_string().as_bytes())) {
        Ok(answer) => answer,
        Err(error) => {
            eprintln!("nobs: POST /scenarios failed: {error}");
            return 1;
        }
    };
    let read = cascade::created(&answer).and_then(|(entries, warnings)| {
        if entries.is_empty() {
            Err(answer.chars().take(300).collect())
        } else {
            Ok((entries, warnings))
        }
    });
    let (entries, warnings) = match read {
        Ok(read) => read,
        Err(shape) => {
            eprintln!("nobs: unexpected response shape: {shape}");
            return 1;
        }
    };
    let mut lines = vec![["ID", "NAME", "STATE"].map(String::from)];
    lines.extend(
        entries
            .iter()
            .map(|entry| [entry.id.clone(), entry.name.clone(), entry.state.clone()]),
    );
    println!("{}", pad_lines(&lines));
    for warning in &warnings {
        eprintln!("  warning: {warning}");
    }
    let count = entries.len();
    let ids: Vec<String> = entries
        .into_iter()
        .map(|entry| entry.id)
        .filter(|id| !id.is_empty())
        .collect();
    if flags.follow {
        follow_scenarios(&sonda, &ids, &["finished"]);
        println!("all scenarios completed");
        return 0;
    }
    println!("registered {count} scenario(s): {}", ids.join(", "));
    println!("  See them:  nobs sonda list");
    println!("  Stop:      nobs sonda delete <id>");
    0
}

fn run_scenarios(flags: ScenariosFlags) -> i32 {
    answer(
        cascade_client(flags.sonda_url, None, |name| std::env::var(name).ok()).list(),
        print_scenarios,
    )
}

fn print_scenarios(body: &str) -> i32 {
    let code = print_table(body);
    if scenario_rows(body).is_ok_and(|rows| rows.is_empty()) {
        println!("No scenarios registered.");
    }
    code
}

#[derive(Default)]
struct Warnings(u32);

impl Warnings {
    fn add(&mut self, text: impl std::fmt::Display) {
        eprintln!("nobs: {text}");
        self.0 += 1;
    }
}

fn run_reset(flags: ResetFlags, located: &Located, extras: &Extras, runner: &dyn Runner) -> i32 {
    let lookup = |name: &str| std::env::var(name).ok();
    let alertmanager = Alertmanager::new(flags.alerts.address(&[&lookup]));
    let loki = Loki::new(flags.logs.address(&[&lookup]));
    let sonda = cascade_client(flags.sonda_url, None, lookup);
    println!("Resetting the environment to its known-good state.");
    let Some(infrahub) = connected(flags.sot.given().as_deref(), flags.token.as_deref()) else {
        return 1;
    };
    let compose = compose_in(located, None);
    let (_, sink) = event_addresses(lookup);
    let mut warnings = Warnings::default();
    reset_infrahub_data(
        &infrahub,
        schema_file(located, None, needs_infrahub("workshop reset")),
        &lab_vars_file(located, None),
        flags.remote,
        &mut warnings,
    );
    match local_or_remote(&infrahub, flags.remote) {
        Ok(()) => clear_workshop_maintenance(&infrahub, &sonda, &sink, &mut warnings),
        Err(error) => warnings.add(format!("maintenance not cleared: {error}")),
    }
    match run_sonda_setup(&compose, runner) {
        Ok(()) => println!("  re-applied sonda-server baseline scenarios (idempotent)"),
        Err(error) => warnings.add(error),
    }
    expire_workshop_silences(&alertmanager, &extras.silence_hints, &mut warnings);
    delete_cascade_scenarios(&sonda, &mut warnings);
    restart_sonda_server_if_wedged(
        &sonda,
        &compose,
        runner,
        &located.environment().cascade_prefix(),
        &mut warnings,
    );
    if !flags.skip_sonda_logs {
        restart_sonda_logs_if_wedged(&loki, &compose, runner, &mut warnings);
    }
    if warnings.0 > 0 {
        return 1;
    }
    println!("environment reset complete — both broken peers should be firing within ~60s");
    0
}

fn reset_infrahub_data(
    infrahub: &Infrahub,
    schema_file: Result<PathBuf, String>,
    lab_file: &Path,
    remote: bool,
    warnings: &mut Warnings,
) {
    let sot = status::row(Service::Sot).label();
    let names = match infrahub.device_names() {
        Ok(names) => names,
        Err(error) => {
            warnings.add(format!("{sot} probe failed: {error} — skipping load check"));
            return;
        }
    };
    if names.len() >= cascade::DEVICES.len() {
        println!("  {sot} already loaded ({} devices)", names.len());
        return;
    }
    println!(
        "{sot} has {} {} record(s); re-loading schema + data",
        names.len(),
        KINDS[0]
    );
    let seed = schema_file
        .and_then(|file| load_into_infrahub(infrahub, Some(&file), lab_file, remote, &mut |_| {}));
    match seed {
        Ok(seed) => println!(
            "  re-loaded Infrahub schema + data ({} device(s) seeded)",
            devices_seeded(&seed)
        ),
        Err(error) => warnings.add(format!("sot load failed: {error}")),
    }
}

fn clear_workshop_maintenance(
    source: &dyn SourceOfTruth,
    sonda: &Sonda,
    sink: &str,
    warnings: &mut Warnings,
) {
    let mut cleared = Vec::new();
    for device in cascade::DEVICES {
        let result = clear_or_set_maintenance(
            source,
            sonda,
            sink,
            Extras::TRIGGER_SOURCE,
            device,
            false,
            &mut |_| {},
        );
        match result {
            Ok(_) => cleared.push(device),
            Err(error) => warnings.add(format!("maintenance --clear failed for {device}: {error}")),
        }
    }
    if !cleared.is_empty() {
        println!("  cleared maintenance on: {}", cleared.join(", "));
    }
}

fn report_unwritable(path: &Path, error: &std::io::Error) {
    eprintln!("nobs: cannot write {}: {error}", path.display());
}

fn write_output(path: &Path, text: &str) -> bool {
    let written = fs::write(path, text);
    if let Err(error) = &written {
        report_unwritable(path, error);
    }
    written.is_ok()
}

fn run_workshop_preflight(flags: PreflightFlags, located: &Located) -> i32 {
    let lookup = |name: &str| std::env::var(name).ok();
    let prometheus = Prometheus::new(flags.metrics.address(&[&lookup]));
    let loki = Loki::new(flags.logs.address(&[&lookup]));
    let grafana_default = Urls::defaults().grafana;
    let grafana = Grafana::new(
        service_address(flags.grafana_url, ("GRAFANA_URL", &grafana_default), lookup),
        &given(lookup("GRAFANA_USER")).unwrap_or_else(|| GRAFANA_LOGIN.to_string()),
        &given(lookup("GRAFANA_PASSWORD")).unwrap_or_else(|| GRAFANA_LOGIN.to_string()),
    );
    let out_dir = flags
        .out_dir
        .filter(|dir| !dir.to_string_lossy().trim().is_empty())
        .or_else(|| given(lookup("PREFLIGHT_OUT_DIR")).map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(PREFLIGHT_OUT_DIR));
    let sonda = cascade_client(flags.sonda_url.clone(), None, lookup);
    let (_, sink) = event_addresses(lookup);
    let Some(infrahub) = connected(flags.sot.given().as_deref(), flags.token.as_deref()) else {
        return 1;
    };
    if let Err(error) = fs::create_dir_all(&out_dir) {
        report_unwritable(&out_dir, &error);
        return 1;
    }
    let dashboards = match layers::dashboards(&located.dir.join("grafana").join("dashboards")) {
        Ok(found) => found,
        Err(error) => {
            eprintln!("nobs: {error}");
            return 1;
        }
    };
    let started = Instant::now();
    println!();
    println!("Data check — waits for the metrics and logs");
    let (waits, code_a) = layers::layer_a(
        &prometheus,
        &loki,
        &located.environment().observability.names,
        layers::Steps {
            flap: || {
                run_flap_interface(
                    FlapInterfaceFlags {
                        device: PREFLIGHT_DEVICE.to_string(),
                        interface: "ethernet-1/1".to_string(),
                        duration: PREFLIGHT_FLAP.duration.to_string(),
                        up_duration: PREFLIGHT_FLAP.up.to_string(),
                        down_duration: PREFLIGHT_FLAP.down.to_string(),
                        cascade_delay: PREFLIGHT_FLAP.delay.to_string(),
                        no_cascade: true,
                        sonda_url: flags.sonda_url,
                        loki_url: None,
                        sonda_api_key: None,
                        follow: false,
                    },
                    located,
                )
            },
            maintenance: || {
                update_maintenance(
                    &infrahub,
                    &sonda,
                    &sink,
                    Extras::TRIGGER_SOURCE,
                    PREFLIGHT_DEVICE,
                    true,
                )
            },
        },
        layers::Timing {
            clock: SystemTime::now,
            sleep: std::thread::sleep,
            now: Instant::now,
        },
        |line| println!("{line}"),
    );
    let layer_a_file = out_dir.join("layer_a.json");
    if !write_output(&layer_a_file, &layers::waits_json(&waits)) {
        return 1;
    }
    println!();
    println!("Data check — wrote {}", layer_a_file.display());
    println!("Dashboard check — the query of each panel");
    let (results, code_b) = layers::layer_b(
        &dashboards,
        |body| grafana.ds_query(body),
        SystemTime::now,
        |line| println!("{line}"),
    );
    let layer_b_file = out_dir.join("layer_b.json");
    if !write_output(&layer_b_file, &layers::dashboards_json(&results)) {
        return 1;
    }
    println!("Dashboard check — wrote {}", layer_b_file.display());
    let report_file = out_dir.join("REPORT.md");
    let tail = layers::tail(
        code_a,
        code_b,
        started.elapsed().as_secs_f64(),
        &report_file,
    );
    println!("{}", tail.layer_c);
    let report = layers::report(
        &located.environment().title,
        &layers::stamp(SystemTime::now()),
        &waits,
        &results,
        code_a,
        code_b,
    );
    if !write_output(&report_file, &report) {
        return 1;
    }
    println!("{}", tail.summary);
    println!("{}", tail.report);
    tail.code
}

fn docker_step(
    compose: &Compose,
    runner: &dyn Runner,
    args: &[OsString],
    label: &str,
) -> Result<(), String> {
    if !compose.file().is_file() {
        return Err(format!(
            "compose file not found: {}",
            compose.file().display()
        ));
    }
    match runner.output(Compose::PROGRAM, args) {
        Ok(output) if output.code == 0 => Ok(()),
        Ok(output) => Err(format!("{label} failed: exited with code {}", output.code)),
        Err(error) => Err(format!(
            "{label} failed: cannot run {}: {error}",
            Compose::PROGRAM
        )),
    }
}

fn run_sonda_setup(compose: &Compose, runner: &dyn Runner) -> Result<(), String> {
    docker_step(
        compose,
        runner,
        &compose.up_attached_args("sonda-setup"),
        "sonda-setup up",
    )
}

fn restart_service(compose: &Compose, runner: &dyn Runner, service: &str) -> Result<(), String> {
    docker_step(
        compose,
        runner,
        &compose.restart_args(&[service.to_string()]),
        &format!("{service} restart"),
    )
}

fn expire_workshop_silences(
    alertmanager: &Alertmanager,
    hints: &[String],
    warnings: &mut Warnings,
) {
    let silences = match alertmanager.silences() {
        Ok(silences) => silences,
        Err(error) => {
            warnings.add(format!(
                "{} fetch failed: {error} — skipping silence cleanup",
                status::row(Service::Alerts).label()
            ));
            return;
        }
    };
    let expired = reset::workshop_silences(&silences, hints)
        .iter()
        .filter(|id| alertmanager.delete_silence(id).is_ok())
        .count();
    if expired > 0 {
        println!("  expired {expired} workshop silence(s)");
    }
}

fn scenario_list(sonda: &Sonda) -> Result<Vec<ScenarioRow>, String> {
    reply_body(sonda.list()).and_then(|body| {
        scenario_rows(&body)
            .map_err(|reason| format!("sonda answered a list nobs cannot read: {reason}"))
    })
}

fn delete_cascade_scenarios(sonda: &Sonda, warnings: &mut Warnings) {
    let rows = match scenario_list(sonda) {
        Ok(rows) => rows,
        Err(error) => {
            warnings.add(format!(
                "Sonda /scenarios fetch failed: {error} — skipping the cleanup of the flap scenarios"
            ));
            return;
        }
    };
    let deleted = reset::cascade_ids(&rows)
        .iter()
        .filter(|id| sonda.delete(id).is_ok_and(|reply| reply.status == 200))
        .count();
    if deleted > 0 {
        println!("  deleted {deleted} leftover flap scenario(s)");
    }
}

fn restart_sonda_server_if_wedged(
    sonda: &Sonda,
    compose: &Compose,
    runner: &dyn Runner,
    cascade_prefix: &str,
    warnings: &mut Warnings,
) {
    let rows = match scenario_list(sonda) {
        Ok(rows) => rows,
        Err(error) => {
            warnings.add(format!(
                "Sonda /scenarios fetch failed: {error} — skipping the check for stuck baseline scenarios"
            ));
            return;
        }
    };
    let wedged = rows
        .iter()
        .filter(|row| row.state == "paused" && !row.id.is_empty() && row.id != "-")
        .filter(|row| {
            reply_body(sonda.show(&row.id))
                .is_ok_and(|body| reset::is_wedged(&body, cascade_prefix))
        })
        .count();
    if wedged == 0 {
        return;
    }
    println!("detected {wedged} stuck baseline scenario(s) after deleting the flap scenarios; restarting sonda-server");
    if let Err(error) = restart_service(compose, runner, "sonda-server") {
        warnings.add(error);
        return;
    }
    std::thread::sleep(WEDGE_PAUSE);
    match run_sonda_setup(compose, runner) {
        Ok(()) => println!("  restarted sonda-server and re-applied baselines"),
        Err(error) => warnings.add(error),
    }
}

fn restart_sonda_logs_if_wedged(
    loki: &Loki,
    compose: &Compose,
    runner: &dyn Runner,
    warnings: &mut Warnings,
) {
    let logs = status::row(Service::Logs).label();
    match loki.query_range(SRL1_DIRECT, 1, 1, SystemTime::now()) {
        Ok(lines) if !lines.is_empty() => return,
        Ok(_) => {}
        Err(error) => {
            warnings.add(format!(
                "{logs} probe failed: {error} — skipping sonda-logs check"
            ));
            return;
        }
    }
    println!("sonda-logs srl1 streams look stuck (no {logs} activity in last 60s); restarting");
    match restart_service(compose, runner, "sonda-logs") {
        Ok(()) => println!("  restarted sonda-logs (loki sink reset)"),
        Err(error) => warnings.add(error),
    }
}

fn run_status(flags: StatusFlags, name: &str) -> i32 {
    let urls = urls(flags, |name| std::env::var(name).ok());
    let probes = probe_all(&urls);
    let paint = styled::stdout_paint();
    println!("{}", status_table(&probes, name, paint));
    if probes.iter().all(|probe| probe.state == State::Ok) {
        return 0;
    }
    if paint.is_none() {
        println!("Some services are not ready yet: give them a minute, or check nobs logs.");
    }
    1
}

fn sonda_client(flags: SondaFlags) -> Sonda {
    let server = given(flags.server)
        .or_else(|| given(std::env::var("SONDA_SERVER_URL").ok()))
        .unwrap_or_else(|| Sonda::DEFAULT_URL.to_string());
    let key = given(flags.api_key).or_else(|| given(std::env::var("SONDA_API_KEY").ok()));
    Sonda::new(server).api_key(key)
}

fn screen_start(
    here: &Path,
    given_dir: Option<&Path>,
    flags: SondaFlags,
) -> Result<nobs_tui::Start, String> {
    screen_start_with(here, given_dir, flags, None, &|name| {
        std::env::var(name).ok()
    })
}

struct Picked<'a> {
    row: &'a nobs_tui::Stack,
    first_lab: Option<&'a Located>,
}

fn screen_start_with(
    here: &Path,
    given_dir: Option<&Path>,
    flags: SondaFlags,
    picked: Option<Picked<'_>>,
    process: &dyn Fn(&str) -> Option<String>,
) -> Result<nobs_tui::Start, String> {
    let program = std::env::current_exe()
        .map_err(|error| format!("cannot find the running program: {error}"))?;
    let sonda = nobs_tui::SondaTarget {
        server: given(flags.server).or_else(|| given(process("SONDA_SERVER_URL"))),
        api_key: given(flags.api_key).or_else(|| given(process("SONDA_API_KEY"))),
    };
    let home = nobs_tui::Workbench::Services;
    let found = match &picked {
        Some(picked) if picked.row.kind == nobs_tui::StackKind::Sonda => Err(LocateError::NotFound),
        Some(picked) => locate(here, Some(&picked.row.path)),
        None => locate(here, given_dir),
    };
    match found {
        Ok(located) => {
            let located = Located {
                dir: here.join(&located.dir),
                ..located
            };
            let environments = environment_list(here, given_dir)?;
            let stacks = match &picked {
                Some(picked) => picked_rows(here, &located, picked.first_lab, environments)?,
                None => nobs_tui::shell::stacks(Some(&located), environments)?,
            };
            let lab_env = stacks
                .iter()
                .find(|stack| stack.path == located.dir)
                .map(|stack| &stack.env);
            let lab_file = |name: &str| lab_env.and_then(|env| env.get(name)).map(str::to_string);
            let lookup = |name: &str| given(process(name)).or_else(|| given(lab_file(name)));
            let urls = Urls::from_lookup(&[process, &lab_file]);
            let environment = located.environment();
            let (source, source_error, source_service): (
                Option<std::sync::Arc<dyn SourceOfTruth>>,
                _,
                _,
            ) = match sot::open(&environment, &located.dir, None, None, None, &lookup).1 {
                Ok(source) => (
                    Some(std::sync::Arc::from(source)),
                    None,
                    matches!(environment.sot.backend, Backend::Infrahub { .. })
                        .then_some(Service::Sot),
                ),
                Err(text) => (None, Some(text), None),
            };
            let nodes = located.nodes();
            let topology = Some(located.topology());
            let home = match located.kind {
                _ if nodes.is_some() => nobs_tui::Workbench::Lab,
                Kind::Environment(_) => nobs_tui::Workbench::Devices,
                Kind::LabcliLab if environment.sot.backend != Backend::NoFile => {
                    nobs_tui::Workbench::Devices
                }
                _ => home,
            };
            let shell = [device::USER, device::PASSWORD].map(|name| (name, process(name)));
            let dir = located.dir.clone();
            let login = std::sync::Arc::new(move |name: &str| {
                let set = shell
                    .iter()
                    .find(|(key, _)| *key == name)
                    .and_then(|(_, value)| value.clone());
                device::credential(name, set, &read_env(&dir).unwrap_or_default())
            });
            Ok(nobs_tui::Start {
                stacks,
                lab: Some(located),
                nodes,
                topology,
                sonda,
                home,
                source,
                source_error,
                source_service,
                backend: Some(environment.sot.backend),
                urls,
                chooser: false,
                program,
                login,
            })
        }
        Err(LocateError::NotFound) => {
            let environments = environment_list(here, given_dir)?;
            let mut stacks = nobs_tui::shell::stacks(None, environments)?;
            stacks.push(nobs_tui::shell::sonda_only(here)?);
            Ok(nobs_tui::Start {
                lab: None,
                nodes: None,
                topology: None,
                stacks,
                sonda,
                home,
                source: None,
                source_error: None,
                source_service: None,
                backend: None,
                urls: Urls::from_lookup(&[process]),
                chooser: picked.is_none(),
                program,
                login: std::sync::Arc::new(|_| None),
            })
        }
        Err(error) => Err(error.to_string()),
    }
}

fn picked_start(
    here: &Path,
    given_dir: Option<&Path>,
    flags: SondaFlags,
    first_lab: Option<&Located>,
    row: &nobs_tui::Stack,
    process: &dyn Fn(&str) -> Option<String>,
) -> Result<nobs_tui::Start, String> {
    let picked = Picked { row, first_lab };
    screen_start_with(here, given_dir, flags, Some(picked), process)
}

fn picked_rows(
    here: &Path,
    lab: &Located,
    first_lab: Option<&Located>,
    environments: Vec<Found>,
) -> Result<Vec<nobs_tui::Stack>, String> {
    use nobs_tui::shell::{sonda_only, stacks};
    let mut rows = stacks(Some(lab), Vec::new())?;
    match first_lab {
        Some(first) if matches!(first.kind, Kind::BookLab(_)) && first.dir != lab.dir => {
            rows.extend(stacks(Some(first), Vec::new())?);
        }
        _ => {}
    }
    rows.extend(stacks(None, environments)?);
    if first_lab.is_none() {
        rows.push(sonda_only(here)?);
    }
    Ok(rows)
}

struct SudoValidate<R: Runner>(R);

impl<R: Runner + Send + Sync> nobs_tui::Asker for SudoValidate<R> {
    fn ask(&self) -> io::Result<i32> {
        self.0.run(Containerlab::SUDO, &os_strings(&["-v"]))
    }
}

fn nothing_opened(stacks: &[nobs_tui::Stack]) -> String {
    use nobs_tui::shell::{held, Held};
    match held(stacks) {
        Held::Readable => "no environment chosen".to_string(),
        Held::OnlyRefused => "no environment found that nobs can read".to_string(),
        Held::NoEnvironment => LocateError::NotFound.to_string(),
    }
}

fn open_screen(given_dir: Option<&Path>, flags: SondaFlags) -> i32 {
    in_current_folder(|here| {
        let start = match screen_start(here, given_dir, flags.clone()) {
            Ok(start) => start,
            Err(message) => {
                eprintln!("nobs: {message}");
                return 1;
            }
        };
        let runner = std::sync::Arc::new(nobs_core::runner::CapturedRunner);
        let nothing_opened = nothing_opened(&start.stacks);
        let first_lab = start.lab.clone();
        let opener = |row: &nobs_tui::Stack| {
            let first_lab = first_lab.as_ref();
            picked_start(here, given_dir, flags.clone(), first_lab, row, &|name| {
                std::env::var(name).ok()
            })
        };
        match nobs_tui::run(
            start,
            &opener,
            runner,
            std::sync::Arc::new(nobs_tui::Processes),
            std::sync::Arc::new(nobs_tui::Ptys),
            std::sync::Arc::new(SudoValidate(nobs_core::runner::RealRunner)),
        ) {
            Ok(1) => {
                eprintln!("nobs: {nothing_opened}");
                1
            }
            Ok(code) => code,
            Err(error) => {
                eprintln!("nobs: {error}");
                1
            }
        }
    })
}

fn run_sonda(flags: SondaFlags, command: SondaCommand) -> i32 {
    let sonda = sonda_client(flags);
    match command {
        SondaCommand::Health => answer(sonda.health(), print_body),
        SondaCommand::Ready => answer(sonda.ready(), print_body),
        SondaCommand::List => answer(sonda.list(), print_table),
        SondaCommand::Show { id } => answer(sonda.show(&id), print_body),
        SondaCommand::Stats { id } => answer(sonda.stats(&id), print_body),
        SondaCommand::Delete { id } => answer(sonda.delete(&id), print_body),
        SondaCommand::Load { file } => {
            let Some(text) = read_file(&file, |path| fs::read_to_string(path)) else {
                return 1;
            };
            if let Err(reason) = check_runnable(&text) {
                eprintln!("nobs: {}: {reason}", file.display());
                return 1;
            }
            answer(sonda.load(text.as_bytes()), print_body)
        }
        SondaCommand::Event { file } => {
            let Some(bytes) = read_file(&file, |path| fs::read(path)) else {
                return 1;
            };
            answer(sonda.event(&bytes), print_body)
        }
        SondaCommand::Metrics => answer(sonda.metrics(), print_body),
        SondaCommand::Version => answer(sonda.metrics(), print_version),
    }
}

fn read_file<T>(path: &Path, read: impl FnOnce(&Path) -> std::io::Result<T>) -> Option<T> {
    read(path)
        .map_err(|error| eprintln!("nobs: {}: {error}", path.display()))
        .ok()
}

fn answer(result: Result<Reply, String>, print: impl FnOnce(&str) -> i32) -> i32 {
    match result {
        Err(text) => {
            eprintln!("nobs: {text}");
            1
        }
        Ok(reply) if reply.status >= 400 => {
            eprintln!("nobs: sonda answered {}: {}", reply.status, reply.body);
            1
        }
        Ok(reply) => print(&reply.body),
    }
}

fn print_body(body: &str) -> i32 {
    println!("{}", pretty(body).trim_end_matches('\n'));
    0
}

fn print_table(body: &str) -> i32 {
    match scenario_rows(body) {
        Ok(rows) => {
            println!("{}", table(&rows, styled::stdout_paint()));
            0
        }
        Err(reason) => {
            eprintln!("nobs: sonda answered a list nobs cannot read: {reason}");
            1
        }
    }
}

fn print_version(metrics: &str) -> i32 {
    match build_info(metrics) {
        Some(info) => {
            println!("sonda-server {} {}", info.version, info.git_sha);
            0
        }
        None => {
            eprintln!("nobs: sonda answered without sonda_server_build_info");
            1
        }
    }
}

fn table(rows: &[ScenarioRow], paint: Option<Paint>) -> String {
    let header = ["ID", "NAME", "STATE", "ELAPSED", "DEGRADED"].map(String::from);
    let mut lines = vec![header];
    lines.extend(rows.iter().map(|row| {
        [
            row.id.clone(),
            row.name.clone(),
            row.state.clone(),
            match paint {
                Some(_) => time::elapsed(&row.elapsed_secs),
                None => row.elapsed_secs.clone(),
            },
            row.degraded.clone(),
        ]
    }));
    let frame = Frame {
        title: &["scenarios"],
        header: true,
        states: &[2],
        links: &[],
        closing: None,
    };
    styled::table(paint, frame, &lines)
}

fn status_table(probes: &[Probe], name: &str, paint: Option<Paint>) -> String {
    let header = match paint {
        Some(_) => ["Service", "Address", "State"],
        None => ["Service", "URL", "State"],
    };
    let mut lines = vec![header.map(String::from)];
    lines.extend(probes.iter().map(|probe| {
        let row = status::row(probe.target.service);
        [
            match paint {
                Some(_) => row.word.to_string(),
                None => row.label(),
            },
            status::without_login(&probe.target.base),
            match (&probe.state, paint) {
                (State::Down(reason), Some(_)) => format!("down ({})", plain_reason(reason)),
                (state, _) => state_text(state),
            },
        ]
    }));
    let not_up = probes
        .iter()
        .filter(|probe| probe.state != State::Ok)
        .count();
    let services = counted(probes.len(), "service");
    let frame = Frame {
        title: &[name, &services],
        header: true,
        states: &[2],
        links: &[1],
        closing: (not_up > 0).then(|| {
            format!(
                "{not_up} of {services} {} not up yet. Run nobs status again in a few seconds.",
                if not_up == 1 { "is" } else { "are" }
            )
        }),
    };
    styled::table(paint, frame, &lines)
}

fn alerts_table(alerts: &[Alert], names: &Names, now: i64, paint: Option<Paint>) -> String {
    let header = ["Alertname", "Severity", "Device / target", "State", "Age"].map(String::from);
    let mut lines = vec![header];
    lines.extend(
        alerts
            .iter()
            .map(|alert| alert_row(alert, names, now, paint.is_some())),
    );
    let firing = alerts
        .iter()
        .filter(|alert| alert.state_word() == "firing")
        .count();
    let frame = Frame {
        title: &["alerts"],
        header: true,
        states: &[3],
        links: &[],
        closing: (firing > 0).then(|| {
            format!(
                "{} firing. Run nobs to follow the alerts on the screen.",
                counted(firing, "alert")
            )
        }),
    };
    styled::table(paint, frame, &lines)
}

fn alert_row(alert: &Alert, names: &Names, now: i64, styled: bool) -> [String; 5] {
    let label = |name: &str| alert.labels.get(name).map_or("", String::as_str);
    let or_dash = |text: &str| String::from(if text.is_empty() { DASH } else { text });
    let device = or_dash(label(&names.device));
    let target = match [names.bgp.peer.as_str(), "interface"]
        .into_iter()
        .map(label)
        .find(|text| !text.is_empty())
    {
        Some(peer) => format!("{device} → {peer}"),
        None => device,
    };
    [
        alert
            .labels
            .get("alertname")
            .cloned()
            .unwrap_or_else(|| DASH.to_string()),
        or_dash(label("severity")),
        target,
        alert.state_word(),
        if styled {
            time::age(&alert.starts_at, now)
        } else {
            time::age_plain(&alert.starts_at, now)
        },
    ]
}

fn silences_table(silences: &[Silence], now: i64, paint: Option<Paint>) -> String {
    let header = [
        "ID",
        "State",
        "Starts (UTC)",
        "Ends (UTC)",
        "Remaining",
        "Matchers",
        "Creator",
    ]
    .map(String::from);
    let mut lines = vec![header];
    lines.extend(
        silences
            .iter()
            .map(|silence| silence_row(silence, now, paint.is_some())),
    );
    let frame = Frame {
        title: &["silences"],
        header: true,
        states: &[1],
        links: &[],
        closing: None,
    };
    styled::table(paint, frame, &lines)
}

fn silence_row(silence: &Silence, now: i64, styled: bool) -> [String; 7] {
    let first = |text: &str, count: usize| text.chars().take(count).collect::<String>();
    [
        format!("{}…", first(&silence.id, 12)),
        if silence.state.is_empty() {
            "?".to_string()
        } else {
            silence.state.clone()
        },
        time::clock(&silence.starts_at),
        time::clock(&silence.ends_at),
        if styled {
            time::remaining(&silence.ends_at, now)
        } else {
            time::remaining_plain(&silence.ends_at, now)
        },
        silence
            .matchers
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join(", "),
        first(&silence.created_by, 14),
    ]
}

fn state_text(state: &State) -> String {
    match state {
        State::Ok => "ok".to_string(),
        State::Http(code) => format!("http {code}"),
        State::Down(reason) => format!("down ({reason})"),
    }
}

fn plain_reason(reason: &str) -> &'static str {
    let reason = reason.to_lowercase();
    if reason.contains("connection refused") || reason.contains("connection failed") {
        "no answer"
    } else if reason.starts_with("timeout") {
        "no answer in time"
    } else if reason.contains("host not found") {
        "host not found"
    } else {
        "cannot reach"
    }
}

fn pad_lines<const N: usize>(lines: &[[String; N]]) -> String {
    let widths: [usize; N] = std::array::from_fn(|i| {
        lines
            .iter()
            .map(|l| l[i].chars().count())
            .max()
            .unwrap_or(0)
    });
    lines
        .iter()
        .map(|line| {
            let cells: Vec<String> = line
                .iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect();
            cells.join("  ").trim_end().to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn run_docker(runner: &dyn Runner, args: &[OsString]) -> i32 {
    docker_code(runner.run(Compose::PROGRAM, args))
}

fn docker_code(result: io::Result<i32>) -> i32 {
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("nobs: cannot run {}: {error}", Compose::PROGRAM);
            1
        }
    }
}

fn parse_network_action(word: &str) -> Result<NetworkAction, String> {
    NetworkAction::ALL
        .into_iter()
        .find(|action| action.word() == word)
        .ok_or_else(|| format!("unknown network action: {word}"))
}

fn network_actions_help() -> String {
    format!(
        "One of {}",
        NetworkAction::ALL.map(NetworkAction::word).join(", ")
    )
}

#[derive(Clone)]
struct NetworkActionParser;

impl clap::builder::TypedValueParser for NetworkActionParser {
    type Value = NetworkAction;

    fn parse_ref(
        &self,
        command: &clap::Command,
        argument: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<NetworkAction, clap::Error> {
        parse_network_action.parse_ref(command, argument, value)
    }

    fn possible_values(
        &self,
    ) -> Option<Box<dyn Iterator<Item = clap::builder::PossibleValue> + '_>> {
        Some(Box::new(NetworkAction::ALL.into_iter().map(|action| {
            clap::builder::PossibleValue::new(action.word())
        })))
    }
}

#[cfg(test)]
mod tests {
    mod listing {
        include!("../tests/support/listing.rs");
    }

    use super::*;
    use listing::listing;
    use nobs_core::device::{FakeTerminal, FakeTransport};
    use nobs_core::runner::FakeRunner;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_refusal_to_load_into_a_remote_address_hides_its_login() {
        let infrahub = Infrahub::new("http://nobs-t-x:nobs-t-not-a-secret@sot.example:8000", "");
        let refusal = local_or_remote(&infrahub, false).unwrap_err();
        assert!(!refusal.contains("nobs-t-not-a-secret"), "{refusal}");
        assert!(refusal.contains("sot.example:8000"), "{refusal}");
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nobs-cli-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn closed_host() -> String {
        "127.0.0.1:1".to_string()
    }

    fn passing() -> FakeRunner {
        FakeRunner::answering_for(&[
            ("docker", "Docker version 1\n"),
            ("sysctl", "38654705664\n"),
            (
                "df",
                "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk3s5 971350180 1000 209715200 2% /\n",
            ),
        ])
    }

    fn two_environments(name: &str) -> Scratch {
        let scratch = Scratch::new(name);
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
        for (folder, source) in [
            ("one", "env-one"),
            ("two", "environments-repo/environments/nobs-t-two"),
        ] {
            let dir = scratch.0.join("environments").join(folder);
            fs::create_dir_all(&dir).unwrap();
            fs::copy(
                fixtures.join(source).join("nobs.toml"),
                dir.join("nobs.toml"),
            )
            .unwrap();
            fs::write(dir.join(".env.example"), format!("FROM={folder}\n")).unwrap();
        }
        scratch
    }

    fn check(name: &str, status: Status, detail: &str) -> Check {
        Check {
            name: name.to_string(),
            status,
            detail: detail.to_string(),
        }
    }

    fn flags_all(text: Option<&str>) -> StatusFlags {
        let flag = || text.map(String::from);
        StatusFlags {
            metrics: MetricsUrl {
                new: None,
                old: flag(),
            },
            logs: LogsUrl {
                new: None,
                old: flag(),
            },
            alerts: AlertsUrl {
                new: None,
                old: flag(),
                older: None,
            },
            sot: SotUrl {
                new: None,
                old: flag(),
                older: None,
            },
            grafana_url: flag(),
            flows: FlowsUrl {
                new: None,
                old: flag(),
            },
            sonda_url: flag(),
        }
    }

    fn variables(name: &str) -> Option<String> {
        match name {
            "PROMETHEUS_URL" => Some("http://var-prometheus".to_string()),
            "LOKI_URL" => Some("http://var-loki".to_string()),
            "ALERTMANAGER_URL" => Some("http://var-alertmanager".to_string()),
            "INFRAHUB_ADDRESS" => Some("http://var-infrahub".to_string()),
            _ => None,
        }
    }

    fn with_variables_only() -> Urls {
        Urls {
            prometheus: "http://var-prometheus".to_string(),
            loki: "http://var-loki".to_string(),
            alertmanager: "http://var-alertmanager".to_string(),
            infrahub: "http://var-infrahub".to_string(),
            set: vec![
                Service::Metrics,
                Service::Logs,
                Service::Alerts,
                Service::Sot,
            ],
            ..Urls::defaults()
        }
    }

    #[test]
    fn with_no_flag_and_no_variable_each_address_is_its_own_default() {
        assert_eq!(urls(flags_all(None), |_| None), Urls::defaults());
    }

    #[test]
    fn each_variable_gives_its_own_address_when_there_is_no_flag() {
        assert_eq!(urls(flags_all(None), variables), with_variables_only());
    }

    #[test]
    fn each_flag_gives_its_own_address_and_beats_the_variable() {
        let flags = StatusFlags {
            metrics: MetricsUrl {
                new: None,
                old: Some("http://flag-prometheus".to_string()),
            },
            logs: LogsUrl {
                new: None,
                old: Some("http://flag-loki".to_string()),
            },
            alerts: AlertsUrl {
                new: None,
                old: Some("http://flag-alertmanager".to_string()),
                older: None,
            },
            sot: SotUrl {
                new: None,
                old: Some("http://flag-infrahub".to_string()),
                older: None,
            },
            grafana_url: Some("http://flag-grafana".to_string()),
            flows: FlowsUrl {
                new: None,
                old: Some("http://flag-prefect".to_string()),
            },
            sonda_url: Some("http://flag-sonda".to_string()),
        };

        assert_eq!(
            urls(flags, variables),
            Urls {
                grafana: "http://flag-grafana".to_string(),
                prometheus: "http://flag-prometheus".to_string(),
                loki: "http://flag-loki".to_string(),
                alertmanager: "http://flag-alertmanager".to_string(),
                infrahub: "http://flag-infrahub".to_string(),
                prefect: "http://flag-prefect".to_string(),
                sonda: "http://flag-sonda".to_string(),
                set: with_variables_only().set,
            }
        );
    }

    #[test]
    fn a_blank_flag_counts_as_not_given() {
        assert_eq!(urls(flags_all(Some(" ")), variables), with_variables_only());
        assert_eq!(urls(flags_all(Some("")), |_| None), Urls::defaults());
    }

    #[test]
    fn a_blank_variable_counts_as_not_given() {
        assert_eq!(
            urls(flags_all(None), |_| Some("  ".to_string())),
            Urls::defaults()
        );
    }

    #[test]
    fn the_alertmanager_address_is_the_flag_then_the_variable_then_the_default() {
        let variable = |_: &str| Some("http://var-alertmanager".to_string());

        assert_eq!(
            status::address(Service::Alerts, &[Some("http://flag")], &[&variable]),
            "http://flag"
        );
        assert_eq!(
            status::address(Service::Alerts, &[Some(" ")], &[&variable]),
            "http://var-alertmanager"
        );
        assert_eq!(
            status::address(Service::Alerts, &[None], &[&variable]),
            "http://var-alertmanager"
        );
        assert_eq!(
            status::address(Service::Alerts, &[Some("")], &[&|_| Some("  ".to_string())]),
            "http://localhost:9093"
        );
    }

    #[test]
    fn the_loki_and_prometheus_addresses_are_the_flag_then_the_variable_then_the_default() {
        let blank = |_: &str| Some("  ".to_string());
        let cases = [
            (Service::Logs, "LOKI_URL", "http://localhost:3001"),
            (Service::Metrics, "PROMETHEUS_URL", "http://localhost:9090"),
        ];

        for (service, name, default) in cases {
            let variable = move |asked: &str| (asked == name).then(|| format!("http://var-{name}"));

            assert_eq!(
                status::address(service, &[Some("http://flag")], &[&variable]),
                "http://flag"
            );
            assert_eq!(
                status::address(service, &[Some(" ")], &[&variable]),
                format!("http://var-{name}")
            );
            assert_eq!(
                status::address(service, &[None], &[&variable]),
                format!("http://var-{name}")
            );
            assert_eq!(status::address(service, &[None], &[&|_| None]), default);
            assert_eq!(status::address(service, &[Some("")], &[&blank]), default);
        }
    }

    #[test]
    fn the_prefect_and_webhook_addresses_are_the_flag_then_the_variable_then_the_default() {
        let blank = |_: &str| Some("  ".to_string());
        type Address = fn(Option<&str>, &dyn Fn(&str) -> Option<String>) -> String;
        let cases: [(Address, &str, &str); 2] = [
            (
                |flag, lookup| status::address(Service::Flows, &[flag], &[lookup]),
                "PREFECT_API_URL",
                "http://localhost:4200",
            ),
            (
                |flag, lookup| service_address(flag.map(String::from), WEBHOOK_ADDRESS, lookup),
                "WEBHOOK_URL",
                "http://localhost:9997/v1/api/webhook",
            ),
        ];

        for (address, name, default) in cases {
            let variable = move |asked: &str| (asked == name).then(|| format!("http://var-{name}"));

            assert_eq!(address(Some("http://flag"), &variable), "http://flag");
            assert_eq!(address(Some(" "), &variable), format!("http://var-{name}"));
            assert_eq!(address(None, &|_| None), default);
            assert_eq!(address(Some(""), &blank), default);
        }
    }

    const NEW: &str = "http://127.0.0.1:19001";
    const OLD: &str = "http://127.0.0.1:19002";

    #[test]
    fn the_new_and_the_old_flag_of_one_kind_parse_on_one_line_and_the_new_one_is_given() {
        for line in [
            ["nobs", "status", "--metrics-url", NEW, "--prom-url", OLD],
            ["nobs", "status", "--prom-url", OLD, "--metrics-url", NEW],
        ] {
            let parsed = Cli::try_parse_from(line).unwrap();
            let Some(Command::Plain(PlainCommand::Status { flags })) = parsed.command else {
                panic!("{line:?} is not status");
            };
            assert_eq!(
                status::given(Service::Metrics, &flags.metrics.flags(), &[]),
                Some(NEW.to_string()),
                "{line:?}"
            );
        }
    }

    #[test]
    fn every_old_word_still_parses() {
        let commands: [(&[&str], &[&str]); 13] = [
            (
                &["status"],
                &[
                    "--prom-url",
                    "--loki-url",
                    "--am-url",
                    "--infrahub-url",
                    "--prefect-url",
                ],
            ),
            (&["alerts"], &["--am-url"]),
            (&["silences"], &["--am-url"]),
            (&["workshop", "page"], &["--am-url"]),
            (&["workshop", "rca"], &["--loki-url"]),
            (
                &["workshop", "cycle", "srl1", "10.1.99.2"],
                &["--am-url", "--loki-url", "--prefect-url"],
            ),
            (
                &["workshop", "evidence", "srl1", "10.1.99.2"],
                &["--prom-url", "--loki-url", "--infrahub-url"],
            ),
            (
                &["workshop", "try-it"],
                &["--prom-url", "--loki-url", "--am-url", "--infrahub-url"],
            ),
            (
                &["workshop", "preflight"],
                &["--prom-url", "--loki-url", "--infrahub-url"],
            ),
            (
                &["workshop", "reset"],
                &["--alertmanager-url", "--loki-url", "--infrahub-url"],
            ),
            (&["devices"], &["--infrahub-url"]),
            (&["sot", "load"], &["--address"]),
            (&["maintenance", "-d", "srl1"], &["--address"]),
        ];
        let schema: (&[&str], &[&str]) = (&["sot", "schema", "schema.yml"], &["--address"]);

        for (command, words) in commands.into_iter().chain([schema]) {
            for word in words {
                let mut line: Vec<&str> = vec!["nobs"];
                line.extend(command);
                line.extend([*word, OLD]);
                assert!(Cli::try_parse_from(&line).is_ok(), "{line:?}");
            }
        }
    }

    #[test]
    fn every_new_flag_help_has_the_form_of_the_table() {
        let kinds = [
            (
                Service::Metrics,
                "the metrics service",
                ["metrics-url", "prom-url", ""],
            ),
            (
                Service::Logs,
                "the logs service",
                ["logs-url", "loki-url", ""],
            ),
            (
                Service::Alerts,
                "the alerts service",
                ["alerts-url", "am-url", "alertmanager-url"],
            ),
            (
                Service::Sot,
                "the source of truth",
                ["sot-url", "infrahub-url", "address"],
            ),
            (
                Service::Flows,
                "the flows service",
                ["flows-url", "prefect-url", ""],
            ),
        ];
        let command = Cli::command();
        let status = command.find_subcommand("status").unwrap();
        let argument = |id: &str| {
            status
                .get_arguments()
                .find(|argument| argument.get_id() == id)
                .unwrap_or_else(|| panic!("no argument {id}"))
        };

        for (service, noun, [new, old, older]) in kinds {
            let row = status::row(service);
            let new = argument(new);
            let olds: Vec<&clap::Arg> = [old, older]
                .into_iter()
                .filter(|id| !id.is_empty())
                .map(argument)
                .collect();
            let mut old_names: Vec<String> = olds
                .iter()
                .map(|argument| format!("--{}", argument.get_long().unwrap()))
                .collect();
            old_names.extend(row.old_setting.map(String::from));
            let (names, work) = if old_names.len() == 1 {
                ("name", "works")
            } else {
                ("names", "work")
            };
            let expected = format!(
                "Address of {noun}; nobs looks at --{}, then {}, then {} (old {names}, still {work}: {})",
                new.get_long().unwrap(),
                row.setting.unwrap(),
                row.default,
                old_names.join(", ")
            );

            assert_eq!(new.get_help().unwrap().to_string(), expected);
            assert!(!new.is_hide_set(), "{expected}");
            for old in olds {
                assert!(old.is_hide_set(), "{:?}", old.get_long());
            }
        }
    }

    fn pair_cases(name: &str) -> [(Vec<String>, bool); 5] {
        let on = format!("--{name}");
        let off = format!("--no-{name}");
        [
            (vec![], false),
            (vec![on.clone()], true),
            (vec![off.clone()], false),
            (vec![on.clone(), off.clone()], false),
            (vec![off, on], true),
        ]
    }

    #[test]
    fn the_last_of_verbose_and_no_verbose_wins() {
        for (flags, expected) in pair_cases("verbose") {
            let mut line = vec!["nobs".to_string(), "docker".into(), "build".into()];
            line.extend(flags);
            let cli = Cli::try_parse_from(&line).unwrap();
            let verbose = match cli.command {
                Some(Command::Docker {
                    command: DockerCommand::Build { .. },
                }) => cli.verbose,
                other => panic!("{other:?}"),
            };

            assert_eq!(verbose, expected, "{line:?}");
        }
    }

    #[test]
    fn the_last_of_build_and_no_build_wins() {
        for (flags, expected) in pair_cases("build") {
            let mut line = vec!["nobs".to_string(), "up".into()];
            line.extend(flags);
            let build = match Cli::try_parse_from(&line).unwrap().command {
                Some(Command::Plain(PlainCommand::Up { build, .. })) => build,
                other => panic!("{other:?}"),
            };

            assert_eq!(build, expected, "{line:?}");
        }
    }

    #[test]
    fn every_action_that_needs_a_target_names_action_run_and_its_targets() {
        let usages: Vec<String> = actions::ACTIONS
            .iter()
            .filter(|action| {
                let words = ["nobs".to_string()]
                    .into_iter()
                    .chain(action_words(action.commands[0], &[]));
                Cli::try_parse_from(words).is_err_and(|error| {
                    error.kind() == clap::error::ErrorKind::MissingRequiredArgument
                })
            })
            .map(action_usage)
            .collect();
        let interfaces = "nobs devices lists the devices; the screen (nobs) lists the interfaces of a device in its interfaces tab";
        assert_eq!(
            usages,
            [
                "Usage: nobs action run network <action>".to_string(),
                "Usage: nobs action run exec <service>\nnobs ps lists the services".to_string(),
                "Usage: nobs action run maintenance --device <device>\nnobs devices lists the devices".to_string(),
                "Usage: nobs action run fetch <device>\nnobs devices lists the devices".to_string(),
                "Usage: nobs action run run <device> <command>\nnobs devices lists the devices".to_string(),
                "Usage: nobs action run push <device>\nnobs devices lists the devices".to_string(),
                "Usage: nobs action run shell <device>\nnobs devices lists the devices".to_string(),
                format!("Usage: nobs action run flap <device> <interface>\n{interfaces}"),
                "Usage: nobs action run scenario-load <file>".to_string(),
                "Usage: nobs action run scenario-delete <id>\nnobs scenarios lists the scenarios and their ids".to_string(),
                "Usage: nobs action run event <file>".to_string(),
                "Usage: nobs action run cycle <device> <peer>\nnobs devices lists the devices".to_string(),
            ]
        );
    }

    #[test]
    fn the_flap_help_gives_the_limits_of_the_constants_the_check_uses() {
        let command = Cli::command();
        let flap = command
            .find_subcommand("device")
            .and_then(|device| device.find_subcommand("flap"))
            .unwrap();
        let help = |id: &str| {
            flap.get_arguments()
                .find(|argument| argument.get_id() == id)
                .and_then(|argument| argument.get_help())
                .unwrap_or_else(|| panic!("no help for {id}"))
                .to_string()
        };
        let delays = format!("; {}", device::delay_limits());
        let counts = format!("; {}", device::count_limits());

        assert!(help("delay").ends_with(&delays), "{}", help("delay"));
        assert!(help("count").ends_with(&counts), "{}", help("count"));
    }

    #[test]
    fn the_preflight_flap_stays_down_past_the_delay_long_enough_for_the_lines_the_check_wants() {
        let body = cascade::interface_cascade(
            "nobs-t",
            "nobs-t",
            PREFLIGHT_DEVICE,
            "ethernet-1/1",
            &PREFLIGHT_FLAP,
            "http://nobs-t-loki",
        )
        .unwrap();
        let lines = body["scenarios"]
            .as_array()
            .unwrap()
            .iter()
            .find(|scenario| scenario["signal_type"] == "logs")
            .unwrap();
        let rate = lines["rate"].as_f64().unwrap();
        let delay = cascade::seconds(lines["delay"]["open"].as_str().unwrap()).unwrap();
        let down = cascade::seconds(PREFLIGHT_FLAP.down).unwrap();
        let needed = delay + layers::FLAP_LINES_AT_LEAST as f64 / rate;

        assert!(down > needed, "down {down}s, needed more than {needed}s");
    }

    #[test]
    fn polling_stops_after_fifteen_tries_when_nothing_is_found() {
        let mut tries = 0;
        let mut pauses = 0;

        let found: Option<()> = poll_until(
            || 0,
            |_| {
                tries += 1;
                None
            },
            || pauses += 1,
        );

        assert_eq!(found, None);
        assert_eq!((tries, pauses), (15, 15));
    }

    #[test]
    fn polling_stops_once_thirty_seconds_have_passed_by_the_clock_it_reads_on_each_try() {
        let mut now = -10;
        let mut tries = 0;

        let found: Option<()> = poll_until(
            || {
                now += 10;
                now
            },
            |_| {
                tries += 1;
                None
            },
            || {},
        );

        assert_eq!(found, None);
        assert_eq!(tries, 3);
    }

    #[test]
    fn the_event_addresses_are_the_variables_then_the_defaults() {
        assert_eq!(
            event_addresses(|_| None),
            (
                "http://localhost:8085".to_string(),
                "http://loki:3001".to_string()
            )
        );
        assert_eq!(
            event_addresses(|name| match name {
                "SONDA_SERVER_URL" => Some("http://var-sonda".to_string()),
                "SONDA_LOKI_SINK_URL" => Some("http://var-sink".to_string()),
                _ => None,
            }),
            (
                "http://var-sonda".to_string(),
                "http://var-sink".to_string()
            )
        );
        assert_eq!(
            event_addresses(|_| Some("  ".to_string())),
            (
                "http://localhost:8085".to_string(),
                "http://loki:3001".to_string()
            )
        );
    }

    #[test]
    fn the_cascade_client_address_is_the_flag_then_the_variable_then_port_8085() {
        let variable =
            |name: &str| (name == "SONDA_SERVER_URL").then(|| "http://var-sonda".to_string());

        assert_eq!(
            cascade_client(None, None, |_| None).url(),
            "http://localhost:8085"
        );
        assert_eq!(
            cascade_client(None, None, variable).url(),
            "http://var-sonda"
        );
        assert_eq!(
            cascade_client(Some("http://flag-sonda".to_string()), None, variable).url(),
            "http://flag-sonda"
        );
    }

    const NOW: i64 = 1_793_960_130 + 42;

    fn alert(labels: &[(&str, &str)], state: &str, silenced: bool, inhibited: bool) -> Alert {
        Alert {
            labels: labels
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            state: state.to_string(),
            silenced,
            inhibited,
            starts_at: "2026-11-06T10:15:30Z".to_string(),
            silenced_by: Vec::new(),
            annotations: BTreeMap::new(),
        }
    }

    #[test]
    fn an_alert_row_follows_the_label_and_state_rules() {
        let row = |labels: &[(&str, &str)], state: &str, silenced, inhibited| {
            alert_row(
                &alert(labels, state, silenced, inhibited),
                &Names::default(),
                NOW,
                false,
            )
        };

        assert_eq!(row(&[], "", false, false), ["—", "—", "—", "—", "42s"]);
        assert_eq!(
            row(
                &[
                    ("alertname", "A"),
                    ("severity", "critical"),
                    ("device", "srl1"),
                    ("interface", "ethernet-1/1"),
                ],
                "active",
                false,
                false
            ),
            ["A", "critical", "srl1 → ethernet-1/1", "firing", "42s"]
        );
        assert_eq!(
            row(
                &[
                    ("severity", ""),
                    ("peer_address", "10.0.0.2"),
                    ("interface", "ethernet-1/1")
                ],
                "active",
                false,
                true
            ),
            ["—", "—", "— → 10.0.0.2", "inhibited", "42s"]
        );
        assert_eq!(
            row(
                &[("device", "srl1"), ("peer_address", "")],
                "Suppressed",
                false,
                false
            )[2..4],
            ["srl1", "suppressed"]
        );
        assert_eq!(row(&[], "ACTIVE", true, true)[3], "silenced");
    }

    #[test]
    fn an_alert_row_reads_the_device_and_peer_labels_from_the_map() {
        let mut names = Names {
            device: "host".to_string(),
            ..Names::default()
        };
        names.bgp.peer = "neighbor".to_string();
        let renamed = alert(
            &[("host", "srl1"), ("neighbor", "10.0.0.2"), ("device", "x")],
            "active",
            false,
            false,
        );

        assert_eq!(
            alert_row(&renamed, &names, NOW, false)[2],
            "srl1 → 10.0.0.2"
        );
    }

    #[test]
    fn a_silence_row_cuts_the_id_and_creator_by_character_and_marks_a_missing_state() {
        let silence = Silence {
            id: "é".repeat(13),
            state: String::new(),
            starts_at: "2026-11-06T10:00:00.000Z".to_string(),
            ends_at: "2026-11-06T10:17:35.000Z".to_string(),
            matchers: vec![
                ("alertname".to_string(), "A".to_string()),
                ("device".to_string(), "srl1".to_string()),
            ],
            created_by: "ü".repeat(15),
            comment: String::new(),
        };

        assert_eq!(
            silence_row(&silence, NOW - 42, false),
            [
                format!("{}…", "é".repeat(12)),
                "?".to_string(),
                "10:00:00".to_string(),
                "10:17:35".to_string(),
                "2m5s".to_string(),
                "alertname=A, device=srl1".to_string(),
                "ü".repeat(14),
            ]
        );
    }

    #[test]
    fn the_checks_are_lines_with_padded_name_and_status_and_no_trailing_spaces() {
        let checks = [
            check("docker", Status::Ok, "Docker version 27.0.1"),
            check("compose", Status::Ok, ""),
            check("memory", Status::Warn, "7 GiB"),
            check("disk", Status::Fail, "4 GiB free"),
            check("network", Status::Warn, "no answer from github.com"),
        ];

        assert_eq!(
            check_lines(&checks),
            [
                "docker   ok    Docker version 27.0.1",
                "compose  ok",
                "memory   warn  7 GiB",
                "disk     fail  4 GiB free",
                "network  warn  no answer from github.com",
            ]
        );
    }

    #[test]
    fn preflight_exits_1_when_a_check_fails_and_0_when_none_does() {
        let scratch = Scratch::new("preflight");
        let host = closed_host();

        assert_eq!(
            run_preflight(&FakeRunner::failing(), &scratch.0, &[&host]),
            1
        );
        assert_eq!(run_preflight(&passing(), &scratch.0, &[&host]), 0);
    }

    #[test]
    fn setup_outside_an_environment_lists_the_environments_found_and_creates_nothing() {
        let scratch = two_environments("setup-passes");
        let host = closed_host();
        let mut out = Vec::new();

        let code = run_setup(&passing(), &scratch.0, None, &[&host], &mut out);

        assert_eq!(code, 0);
        for folder in ["one", "two"] {
            let env = scratch.0.join("environments").join(folder).join(".env");
            assert!(!env.exists(), "{folder}");
        }
        let root = scratch.0.display();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!(
                "nobs-t-one  Environment one  {root}/environments/one\n\
                 nobs-t-two  Environment two  {root}/environments/two\n\
                 no environment here, so no .env was created; run nobs setup -e <folder> to create one\n"
            )
        );
    }

    #[test]
    fn setup_with_no_environment_anywhere_says_so_and_creates_nothing() {
        let scratch = Scratch::new("setup-none");
        let host = closed_host();
        let mut out = Vec::new();

        let code = run_setup(&passing(), &scratch.0, None, &[&host], &mut out);

        assert_eq!(code, 0);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "no environment found here or below, so no .env was created\n"
        );
    }

    #[test]
    fn setup_lists_a_refused_folder_and_its_last_line_says_what_nobs_can_read() {
        let scratch = Scratch::new("setup-refused");
        let host = closed_host();
        let setup = || {
            let mut out = Vec::new();
            let code = run_setup(&passing(), &scratch.0, None, &[&host], &mut out);
            assert_eq!(code, 0);
            String::from_utf8(out).unwrap()
        };
        let root = scratch.0.display();
        let refused = format!(
            "old-lab  refused: kind: no longer used; nobs.toml now describes an environment  {root}/old-lab\n"
        );

        assert_eq!(
            setup(),
            "no environment found here or below, so no .env was created\n"
        );

        fs::create_dir(scratch.0.join("old-lab")).unwrap();
        fs::write(scratch.0.join("old-lab/nobs.toml"), "kind = \"lab\"\n").unwrap();
        assert_eq!(
            setup(),
            format!("{refused}no environment here that nobs can read, so no .env was created\n")
        );

        fs::create_dir(scratch.0.join("packt")).unwrap();
        fs::write(
            scratch.0.join("packt/nobs.toml"),
            "[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n",
        )
        .unwrap();
        assert_eq!(
            setup(),
            format!(
                "packt  packt  {root}/packt\n{refused}\
                 no environment here, so no .env was created; run nobs setup -e <folder> to create one\n"
            )
        );
    }

    #[test]
    fn setup_inside_an_environment_creates_the_env_file_of_that_environment_alone() {
        let scratch = two_environments("setup-inside");
        let host = closed_host();
        let one = scratch.0.join("environments/one");

        for (here, given) in [
            (one.join("sub"), None),
            (scratch.0.clone(), Some(one.as_path())),
        ] {
            fs::create_dir_all(&here).unwrap();
            let _ = fs::remove_file(one.join(".env"));

            let code = run_setup(&passing(), &here, given, &[&host], &mut Vec::new());

            assert_eq!(code, 0, "{}", here.display());
            assert_eq!(fs::read_to_string(one.join(".env")).unwrap(), "FROM=one\n");
            assert!(!scratch.0.join("environments/two/.env").exists());
        }
    }

    #[test]
    fn setup_copies_the_example_once_and_then_keeps_the_env_file() {
        let scratch = two_environments("setup-once");
        let host = closed_host();
        let one = scratch.0.join("environments/one");

        let mut first = Vec::new();
        assert_eq!(run_setup(&passing(), &one, None, &[&host], &mut first), 0);
        assert_eq!(fs::read_to_string(one.join(".env")).unwrap(), "FROM=one\n");
        fs::write(one.join(".env"), "KEPT=yes\n").unwrap();
        let mut second = Vec::new();
        assert_eq!(run_setup(&passing(), &one, None, &[&host], &mut second), 0);
        assert_eq!(fs::read_to_string(one.join(".env")).unwrap(), "KEPT=yes\n");
        assert_eq!(
            String::from_utf8(first).unwrap(),
            format!("created {}/.env from .env.example\n", one.display())
        );
        assert_eq!(
            String::from_utf8(second).unwrap(),
            format!("kept {}/.env\n", one.display())
        );
    }

    #[test]
    fn setup_creates_nothing_after_a_failed_preflight() {
        let scratch = two_environments("setup-fails");
        let host = closed_host();

        let code = run_setup(
            &FakeRunner::failing(),
            &scratch.0,
            None,
            &[&host],
            &mut Vec::new(),
        );

        assert_eq!(code, 1);
        for folder in ["one", "two"] {
            let env = scratch.0.join("environments").join(folder).join(".env");
            assert!(!env.exists(), "{folder}");
        }
    }

    fn flags(server: Option<&str>) -> SondaFlags {
        SondaFlags {
            server: server.map(str::to_string),
            api_key: None,
        }
    }

    #[test]
    fn an_environment_folder_starts_the_screen_on_that_environment() {
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/env-one");

        let start = screen_start(&here, None, flags(None)).unwrap();

        let lab = start.lab.expect("a located lab");
        assert!(!start.chooser);
        assert!(start
            .stacks
            .iter()
            .any(|stack| stack.kind == nobs_tui::StackKind::Environment && stack.path == lab.dir));
    }

    #[test]
    fn an_empty_folder_starts_the_chooser_with_the_sonda_row_last() {
        let here = Scratch::new("screen-chooser");

        let start = screen_start(&here.0, None, flags(None)).unwrap();

        assert!(start.lab.is_none());
        assert!(start.chooser);
        let last = start.stacks.last().expect("a last stack");
        assert_eq!(last.kind, nobs_tui::StackKind::Sonda);
        assert_eq!(last.path, here.0);
    }

    #[test]
    fn a_folder_above_two_environments_starts_the_chooser_with_both_then_the_sonda_row() {
        let here = Scratch::new("screen-environments-below");
        let folders = ["packt", "autocon5"].map(|name| here.0.join(name));
        for folder in &folders {
            fs::create_dir(folder).unwrap();
            fs::write(
                folder.join("nobs.toml"),
                "[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n",
            )
            .unwrap();
        }
        let [packt, autocon5] = folders;

        let start = screen_start(&here.0, None, flags(None)).unwrap();

        assert!(start.lab.is_none());
        let rows: Vec<_> = start
            .stacks
            .iter()
            .map(|stack| (stack.name.as_str(), stack.kind, stack.path.clone()))
            .collect();
        assert_eq!(
            rows,
            [
                ("autocon5", nobs_tui::StackKind::Environment, autocon5),
                ("packt", nobs_tui::StackKind::Environment, packt),
                ("sonda only", nobs_tui::StackKind::Sonda, here.0.clone()),
            ]
        );
        assert!(start.chooser);
    }

    #[test]
    fn the_message_after_q_says_what_the_list_held() {
        let here = Scratch::new("screen-after-q");
        let message = || nothing_opened(&screen_start(&here.0, None, flags(None)).unwrap().stacks);

        assert_eq!(message(), "no environment found from here");

        fs::create_dir(here.0.join("old-lab")).unwrap();
        fs::write(here.0.join("old-lab/nobs.toml"), "kind = \"lab\"\n").unwrap();
        assert_eq!(message(), "no environment found that nobs can read");

        fs::create_dir(here.0.join("packt")).unwrap();
        fs::write(
            here.0.join("packt/nobs.toml"),
            "[sot]\nbackend = \"file\"\npath = \"devices.yml\"\n",
        )
        .unwrap();
        assert_eq!(message(), "no environment chosen");
    }

    #[test]
    fn the_server_flag_goes_to_the_sonda_target() {
        let here = Scratch::new("screen-flag");

        let start = screen_start(&here.0, None, flags(Some("http://flag:1"))).unwrap();

        assert!(start.chooser);
        let last = start.stacks.last().expect("a last stack");
        assert_eq!(last.name, "sonda only");
        assert_eq!(start.sonda.server.as_deref(), Some("http://flag:1"));
    }

    struct Cwd(PathBuf);

    impl Cwd {
        fn enter(dir: &Path) -> Self {
            let before = std::env::current_dir().unwrap();
            std::env::set_current_dir(dir).unwrap();
            Self(before)
        }
    }

    impl Drop for Cwd {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.0);
        }
    }

    #[test]
    fn a_relative_dir_naming_the_second_environment_selects_that_environment() {
        let scratch = two_environments("screen-relative");
        fs::write(
            scratch.0.join("environments/two/.env"),
            "INFRAHUB_ADDRESS=http://x\n",
        )
        .unwrap();
        let _cwd = Cwd::enter(&scratch.0);
        let here = std::env::current_dir().unwrap();

        let start = screen_start(&here, Some(Path::new("environments/two")), flags(None)).unwrap();

        let model = nobs_tui::Shell::new(start);
        assert_eq!(model.selected_stack(), 1);
        assert_eq!(model.stacks()[1].name, "nobs-t-two");
        assert_eq!(model.sot(), "infrahub");
    }

    fn environment_scratch(name: &str, file_source: bool, env: Option<&str>) -> Scratch {
        let scratch = Scratch::new(name);
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/env-one");
        let mut settings = fs::read_to_string(fixture.join("nobs.toml")).unwrap();
        if file_source {
            settings = settings.replace(
                "backend = \"infrahub\"\nschema = \"infrahub/schema.yml\"\n",
                "backend = \"file\"\npath = \"lab_vars.yml\"\n",
            );
            assert!(settings.contains("backend = \"file\""), "{settings}");
        }
        fs::write(scratch.0.join("nobs.toml"), settings).unwrap();
        fs::copy(fixture.join("lab_vars.yml"), scratch.0.join("lab_vars.yml")).unwrap();
        if let Some(env) = env {
            fs::write(scratch.0.join(".env"), env).unwrap();
        }
        scratch
    }

    #[test]
    fn an_environment_starts_on_the_devices_workbench_and_the_book_lab_on_the_lab_one() {
        let infrahub = environment_scratch(
            "screen-home-infrahub",
            false,
            Some("INFRAHUB_API_TOKEN=nobs-t-token\nINFRAHUB_ADDRESS=http://127.0.0.1:1\n"),
        );
        let start = screen_start_with(&infrahub.0, None, flags(None), None, &|_| None).unwrap();
        assert_eq!(start.home, nobs_tui::Workbench::Devices);
        assert!(start.source.is_some());
        assert!(start.source_error.is_none());
        assert_eq!(start.urls.infrahub, "http://127.0.0.1:1");
        assert_eq!(nobs_tui::Shell::new(start).sot(), "infrahub");

        let book = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/book-lab");
        let start = screen_start_with(&book, None, flags(None), None, &|_| None).unwrap();
        assert_eq!(start.home, nobs_tui::Workbench::Lab);
        assert!(start.source_error.is_none());
        let names: Vec<_> = start
            .source
            .as_ref()
            .unwrap()
            .devices()
            .unwrap()
            .into_iter()
            .map(|device| device.name)
            .collect();
        assert_eq!(names, ["nobs-t-srl1", "nobs-t-srl2"]);
        assert_eq!(nobs_tui::Shell::new(start).sot(), "file");

        let file = environment_scratch("screen-home-file", true, None);
        let start = screen_start_with(&file.0, None, flags(None), None, &|_| None).unwrap();
        assert_eq!(start.home, nobs_tui::Workbench::Devices);
        assert!(start.source_error.is_none());
        assert!(start.source_service.is_none());
        let names: Vec<_> = start
            .source
            .as_ref()
            .unwrap()
            .devices()
            .unwrap()
            .into_iter()
            .map(|device| device.name)
            .collect();
        assert_eq!(names, ["srl1", "srl2"]);
        assert_eq!(nobs_tui::Shell::new(start).sot(), "file");
    }

    #[test]
    fn a_lab_with_nodes_opens_on_the_lab_workbench_and_a_compose_only_lab_does_not() {
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
        let topology = Scratch::new("screen-home-topology");
        fs::create_dir_all(topology.0.join("containerlab")).unwrap();
        fs::copy(
            fixtures.join("labcli-example/containerlab/lab.clab.yml"),
            topology.0.join("containerlab/lab.clab.yml"),
        )
        .unwrap();
        let home = |dir: &Path| {
            screen_start_with(dir, None, flags(None), None, &|_| None)
                .unwrap()
                .home
        };

        assert_eq!(
            home(&fixtures.join("project-two-node")),
            nobs_tui::Workbench::Lab
        );
        assert_eq!(home(&topology.0), nobs_tui::Workbench::Lab);
        assert_eq!(
            home(&fixtures.join("one-service")),
            nobs_tui::Workbench::Services
        );
    }

    #[test]
    fn the_screen_gets_the_nodes_and_the_topology_file_the_typed_commands_use() {
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
        let alone = Scratch::new("screen-start-topology");
        fs::create_dir_all(alone.0.join("containerlab")).unwrap();
        fs::copy(
            fixtures.join("labcli-example/containerlab/lab.clab.yml"),
            alone.0.join("containerlab/lab.clab.yml"),
        )
        .unwrap();
        let project = fixtures.join("project-two-node");
        let start = |dir: &Path| {
            let start = screen_start_with(dir, None, flags(None), None, &|_| None).unwrap();
            (start.nodes, start.topology)
        };

        assert_eq!(
            start(&project),
            (
                Some(nobs_core::locate::Nodes::Project),
                Some(project.join("containerlab/lab.clab.yml"))
            )
        );
        assert_eq!(
            start(&alone.0),
            (
                Some(nobs_core::locate::Nodes::Topology),
                Some(alone.0.join("containerlab/lab.clab.yml"))
            )
        );
        assert_eq!(start(&fixtures.join("one-service")).0, None);
    }

    #[test]
    fn the_screen_takes_the_metrics_address_from_the_first_place_then_the_new_name() {
        type Case = (
            &'static str,
            Option<(&'static str, &'static str)>,
            String,
            Option<String>,
        );
        let cases: [Case; 7] = [
            ("env-new", None, format!("METRICS_URL={NEW}\n"), None),
            ("env-old", None, format!("PROMETHEUS_URL={NEW}\n"), None),
            (
                "shell-old-env-new",
                Some(("PROMETHEUS_URL", NEW)),
                format!("METRICS_URL={OLD}\n"),
                None,
            ),
            (
                "shell-new-env-old",
                Some(("METRICS_URL", NEW)),
                format!("PROMETHEUS_URL={OLD}\n"),
                None,
            ),
            (
                "env-both",
                None,
                format!("PROMETHEUS_URL={OLD}\nMETRICS_URL={NEW}\n"),
                None,
            ),
            (
                "env-then-setup",
                None,
                format!("PROMETHEUS_URL={NEW}\n"),
                Some(format!("METRICS_URL={OLD}\n")),
            ),
            (
                "env-blank-new",
                None,
                format!("METRICS_URL= \nPROMETHEUS_URL={NEW}\n"),
                None,
            ),
        ];

        for (name, shell, env, setup) in cases {
            let lab = environment_scratch(&format!("screen-names-{name}"), true, Some(&env));
            if let Some(setup) = setup {
                fs::write(lab.0.join(".setup.env"), setup).unwrap();
            }
            let process = |asked: &str| {
                shell
                    .filter(|(set, _)| *set == asked)
                    .map(|(_, value)| value.to_string())
            };

            let start = screen_start_with(&lab.0, None, flags(None), None, &process).unwrap();

            assert_eq!(start.urls.prometheus, NEW, "{name}");
            assert!(start.urls.is_set(Service::Metrics), "{name}");
        }
    }

    fn project_lab(name: &str, files: &[(&str, &str)]) -> Scratch {
        let scratch = Scratch::new(name);
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/project-two-node");
        fs::copy(
            fixture.join("nobs_project.yml"),
            scratch.0.join("nobs_project.yml"),
        )
        .unwrap();
        fs::create_dir_all(scratch.0.join("containerlab")).unwrap();
        for (from, to) in files {
            fs::copy(fixture.join(from), scratch.0.join("containerlab").join(to)).unwrap();
        }
        scratch
    }

    #[test]
    fn a_project_lab_shows_its_devices_from_lab_vars() {
        let lab = project_lab(
            "screen-project",
            &[
                ("expected/lab_vars.yml", "lab_vars.yml"),
                ("expected/lab.clab.yml", "lab.clab.yml"),
            ],
        );

        let start = screen_start_with(&lab.0, None, flags(None), None, &|_| None).unwrap();

        assert_eq!(start.home, nobs_tui::Workbench::Lab);
        assert!(start.source_error.is_none());
        let names: Vec<_> = start
            .source
            .as_ref()
            .unwrap()
            .devices()
            .unwrap()
            .into_iter()
            .map(|device| device.name)
            .collect();
        assert_eq!(names, ["nobs-t-srl1", "nobs-t-srl2"]);
        assert_eq!(nobs_tui::Shell::new(start).sot(), "file");
    }

    struct NoDocker;

    impl Runner for NoDocker {
        fn run(&self, _program: &str, _args: &[OsString]) -> io::Result<i32> {
            Err(io::Error::other("nobs-t-no-docker"))
        }

        fn output(&self, _program: &str, _args: &[OsString]) -> io::Result<Output> {
            Err(io::Error::other("nobs-t-no-docker"))
        }
    }

    type Texts = Vec<(
        String,
        Result<String, nobs_core::intended::Failure>,
        Option<nobs_core::device::Syntax>,
    )>;

    fn polled_until(
        updates: &std::sync::mpsc::Receiver<nobs_tui::Update>,
        done: impl Fn(&[String], &Texts) -> bool,
    ) -> (Vec<String>, Texts) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let (mut devices, mut texts) = (Vec::new(), Vec::new());
        while !done(&devices, &texts) {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match updates
                .recv_timeout(left)
                .expect("the pollers gave no such answer")
            {
                nobs_tui::Update::Devices(list) => {
                    devices = list
                        .unwrap()
                        .into_iter()
                        .map(|device| device.name)
                        .collect();
                }
                nobs_tui::Update::Intended(list) => texts = list,
                _ => {}
            }
        }
        (devices, texts)
    }

    #[test]
    fn the_screen_text_equals_device_render_for_the_same_device_and_follows_the_project_file() {
        let lab = project_lab(
            "screen-intended",
            &[
                ("expected/lab_vars.yml", "lab_vars.yml"),
                ("expected/lab.clab.yml", "lab.clab.yml"),
            ],
        );
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/project-two-node");
        fs::create_dir_all(lab.0.join("templates")).unwrap();
        fs::copy(
            fixture.join("templates/srl.j2"),
            lab.0.join("templates/srl.j2"),
        )
        .unwrap();
        let start = screen_start_with(&lab.0, None, flags(None), None, &|_| None).unwrap();
        let located = start.lab.clone().unwrap();
        let command = |name: &str| {
            let (topology, nodes) = device_nodes(&located).unwrap();
            rendered(name, &located, &topology, &nodes)
        };
        let files = nobs_tui::poll::LabFiles::of(&start).unwrap();
        assert!(std::sync::Arc::ptr_eq(
            files.source.as_ref().unwrap(),
            start.source.as_ref().unwrap()
        ));
        let (pollers, updates) = nobs_tui::Pollers::start(
            Arc::new(NoDocker),
            Vec::new(),
            0,
            start.sonda.clone(),
            start
                .source
                .clone()
                .map(|source| (source, start.source_service)),
            Some((
                start.urls.clone(),
                located.environment().observability.names,
            )),
            Some(files),
        );

        let (devices, texts) = polled_until(&updates, |devices, texts| {
            !devices.is_empty() && !texts.is_empty()
        });
        assert_eq!(devices, ["nobs-t-srl1", "nobs-t-srl2"]);
        let srl1 = fs::read_to_string(fixture.join("expected/configs/nobs-t-srl1.cfg")).unwrap();
        assert_eq!(
            texts[0],
            (
                "nobs-t-srl1".to_string(),
                Ok(srl1),
                Some(nobs_core::device::Syntax::SrLinux)
            )
        );
        for (name, text, _) in &texts {
            let text = text.clone().map_err(|failure| failure.to_string());
            assert_eq!(text, command(name), "{name}");
        }

        let path = lab.0.join("nobs_project.yml");
        let vars = fs::read_to_string(&path).unwrap();
        fs::write(&path, vars.replace("nobs-t-srl2", "nobs-t-srl3")).unwrap();
        pollers.send(nobs_tui::Command::Refresh);

        let (_, texts) = polled_until(&updates, |devices, texts| {
            devices == ["nobs-t-srl1", "nobs-t-srl3"]
                && texts
                    .iter()
                    .any(|(name, text, _)| name == "nobs-t-srl2" && text.is_err())
        });
        for (name, text, _) in &texts {
            let text = text.clone().map_err(|failure| failure.to_string());
            assert_eq!(text, command(name), "{name}");
        }
    }

    #[test]
    fn an_environment_file_gives_the_screen_no_lab_files_and_so_no_intended_poller() {
        let with_file = environment_scratch("screen-intended-file", true, None);
        let book = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/book-lab");
        let files = |dir: &Path| {
            let start = screen_start_with(dir, None, flags(None), None, &|_| None).unwrap();
            nobs_tui::poll::LabFiles::of(&start).is_some()
        };

        assert!(!files(&with_file.0));
        assert!(files(&book));
    }

    #[test]
    fn a_server_given_with_the_flag_counts_as_set_for_sonda_in_a_lab() {
        let lab = project_lab(
            "screen-project-server",
            &[("expected/lab.clab.yml", "lab.clab.yml")],
        );
        let reach = |server| {
            let start = screen_start_with(&lab.0, None, flags(server), None, &|_| None).unwrap();
            let mut shell = nobs_tui::Shell::new(start);
            shell.apply(nobs_tui::Update::Services(
                0,
                Ok(Vec::new()),
                Ok(Vec::new()),
            ));
            shell.reach(Service::Sonda)
        };

        assert_eq!(reach(Some("http://s:9")), nobs_tui::shell::Reach::Answers);
        assert_eq!(reach(None), nobs_tui::shell::Reach::NotInLab);
    }

    #[test]
    fn a_project_folder_without_lab_vars_takes_its_devices_from_the_project_file() {
        let lab = project_lab(
            "screen-project-no-vars",
            &[("expected/lab.clab.yml", "lab.clab.yml")],
        );

        let start = screen_start_with(&lab.0, None, flags(None), None, &|_| None).unwrap();

        assert_eq!(start.home, nobs_tui::Workbench::Lab);
        assert!(start.source_error.is_none());
        let names: Vec<_> = start
            .source
            .as_ref()
            .unwrap()
            .devices()
            .unwrap()
            .into_iter()
            .map(|device| device.name)
            .collect();
        assert_eq!(names, ["nobs-t-srl1", "nobs-t-srl2"]);
        assert_eq!(nobs_tui::Shell::new(start).sot(), "file");
    }

    #[test]
    fn an_unreadable_project_file_gives_its_path_and_error_until_it_is_mended() {
        let lab = project_lab(
            "screen-project-bad-vars",
            &[("expected/lab.clab.yml", "lab.clab.yml")],
        );
        let path = lab.0.join("nobs_project.yml");
        let good = fs::read_to_string(&path).unwrap();
        let broken = "main: {}\nvars: {}\n";
        fs::write(&path, broken).unwrap();
        let error = nobs_core::project::read(broken).unwrap_err();

        let start = screen_start_with(&lab.0, None, flags(None), None, &|_| None).unwrap();

        assert_eq!(start.home, nobs_tui::Workbench::Lab);
        assert!(start.source_error.is_none());
        let source = start.source.clone().unwrap();
        let words = format!("{}: {error}", path.display());
        assert_eq!(source.devices().unwrap_err().to_string(), words);
        let mut shell = nobs_tui::Shell::new(start);
        let poll = || nobs_tui::Update::Devices(source.devices().map_err(|e| e.to_string()));
        shell.apply(poll());
        assert_eq!(
            shell.error().map(|(row, text, _)| (row, text)),
            Some((status::row(Service::Sot).word, words.as_str()))
        );
        fs::write(&path, good).unwrap();
        shell.apply(poll());
        assert_eq!(shell.error(), None);
        assert_eq!(source.devices().unwrap().len(), 2);
    }

    #[test]
    fn a_lab_vars_broken_at_the_start_shows_its_words_in_the_sot_error_row_until_it_is_mended() {
        let book_lab = |name: &str| {
            let book = Scratch::new(name);
            fs::create_dir_all(book.0.join("chapters")).unwrap();
            fs::create_dir_all(book.0.join("containerlab")).unwrap();
            fs::write(book.0.join("containerlab/lab.yml"), "").unwrap();
            book
        };
        let book = book_lab("screen-broken-book");
        let missing = book_lab("screen-missing-book");
        let compose = Scratch::new("screen-broken-compose");
        fs::create_dir_all(compose.0.join("containerlab")).unwrap();
        fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/one-service/docker-compose.yml"),
            compose.0.join("docker-compose.yml"),
        )
        .unwrap();
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/project-two-node/expected/lab_vars.yml");

        for (dir, home, broken) in [
            (&book.0, nobs_tui::Workbench::Lab, true),
            (&compose.0, nobs_tui::Workbench::Devices, true),
            (&missing.0, nobs_tui::Workbench::Lab, false),
        ] {
            let path = dir.join("containerlab").join("lab_vars.yml");
            let error = if broken {
                fs::write(&path, "nodes: [\n").unwrap();
                lab_vars::read("nodes: [\n").unwrap_err()
            } else {
                fs::read_to_string(&path).unwrap_err().to_string()
            };
            let words = format!("{}: {error}", path.display());
            let start = screen_start_with(dir, None, flags(None), None, &|_| None).unwrap();
            assert_eq!(start.home, home, "{dir:?}");
            let source = start.source.clone().unwrap();
            let mut shell = nobs_tui::Shell::new(start);
            let poll = || nobs_tui::Update::Devices(source.devices().map_err(|e| e.to_string()));

            shell.apply(poll());
            assert_eq!(
                shell.error().map(|(row, text, _)| (row, text)),
                Some((status::row(Service::Sot).word, words.as_str())),
                "{dir:?}"
            );

            fs::copy(&fixture, &path).unwrap();
            shell.apply(poll());
            assert_eq!(shell.error(), None, "{dir:?}");
        }
    }

    #[test]
    fn the_screen_starts_actions_with_the_running_program() {
        let here = Scratch::new("screen-program");

        let start = screen_start(&here.0, None, flags(None)).unwrap();

        assert_eq!(start.program, std::env::current_exe().unwrap());
    }

    #[test]
    fn an_environment_without_a_token_opens_with_the_source_error_and_no_source() {
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/env-one");

        let start = screen_start_with(&here, None, flags(None), None, &|_| None).unwrap();

        assert_eq!(start.home, nobs_tui::Workbench::Devices);
        assert!(start.source.is_none());
        let text = start.source_error.expect("an open failure");
        assert!(text.contains("INFRAHUB_API_TOKEN"), "{text}");
    }

    #[test]
    fn an_unreadable_env_in_the_start_folder_is_an_error() {
        let here = Scratch::new("screen-bad-env");
        fs::write(here.0.join(".env"), "=x\n").unwrap();

        let error = screen_start(&here.0, None, flags(None)).unwrap_err();
        assert!(error.ends_with("line 1: empty key"), "{error}");
    }

    fn five_environments(name: &str) -> Scratch {
        let root = Scratch::new(name);
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
        let vars = fs::read_to_string(fixtures.join("env-one/lab_vars.yml")).unwrap();
        let file = "[sot]\nbackend = \"file\"\npath = \"lab_vars.yml\"\n";
        let external = format!("{file}[services]\nhost = \"external\"\n");
        let infrahub = "[sot]\nbackend = \"infrahub\"\n";
        for (folder, settings, port) in [
            ("infrahub", Some(infrahub), 1),
            ("file", Some(file), 2),
            ("external", Some(external.as_str()), 3),
            ("book", Some(file), 4),
            ("plain/book", None, 5),
        ] {
            let dir = root.0.join(folder);
            fs::create_dir_all(&dir).unwrap();
            if let Some(settings) = settings {
                fs::write(dir.join("nobs.toml"), settings).unwrap();
            }
            fs::write(dir.join("lab_vars.yml"), &vars).unwrap();
            let env: String = SERVICES
                .iter()
                .filter_map(|row| row.setting)
                .map(|setting| format!("{setting}=http://127.0.0.1:{port}\n"))
                .collect();
            let login = format!(
                "INFRAHUB_API_TOKEN=nobs-t-{port}\n{}=nobs-t-user-{port}\n{}=nobs-t-pass-{port}\n",
                device::USER,
                device::PASSWORD
            );
            fs::write(dir.join(".env"), env + &login).unwrap();
        }
        for (folder, chapters) in [("book", ["b1", "b2"]), ("plain/book", ["p1", "p2"])] {
            let dir = root.0.join(folder);
            fs::create_dir_all(dir.join("containerlab")).unwrap();
            fs::write(dir.join("containerlab/lab.yml"), "").unwrap();
            for chapter in chapters {
                let chapter = dir.join("chapters").join(chapter);
                fs::create_dir_all(&chapter).unwrap();
                fs::write(chapter.join("docker-compose.yml"), "services: {}\n").unwrap();
            }
        }
        root
    }

    fn picked_from(
        first: &nobs_tui::Start,
        (here, given_dir): (&Path, Option<&Path>),
        row: &nobs_tui::Stack,
    ) -> Result<nobs_tui::Start, String> {
        let first_lab = first.lab.as_ref();
        picked_start(here, given_dir, flags(None), first_lab, row, &|_| None)
    }

    fn all_but_the_rows(start: nobs_tui::Start) -> (String, Vec<Option<String>>, String) {
        let login = [device::USER, device::PASSWORD]
            .map(|name| (start.login)(name))
            .to_vec();
        let source = start.source.as_ref().map(|source| {
            source
                .devices()
                .map(|devices| devices.into_iter().map(|device| device.name).collect())
                .map_err(|error| error.to_string())
        });
        let source: Option<Result<Vec<String>, String>> = source;
        let shown = nobs_tui::Start {
            stacks: Vec::new(),
            ..start
        };
        (format!("{shown:?}"), login, format!("{source:?}"))
    }

    fn row_named<'a>(start: &'a nobs_tui::Start, name: &str) -> &'a nobs_tui::Stack {
        start.stacks.iter().find(|row| row.name == name).unwrap()
    }

    fn row_names(start: &nobs_tui::Start) -> Vec<&str> {
        start.stacks.iter().map(|row| row.name.as_str()).collect()
    }

    #[test]
    fn a_pick_gives_the_start_of_that_folder() {
        let root = five_environments("screen-pick");
        let root = &root.0;
        let plain = root.join("plain/book");
        let file = root.join("file");
        let environments = ["book", "external", "file", "infrahub"];
        let from = |here: &Path, given: Option<&Path>| {
            screen_start_with(here, given, flags(None), None, &|_| None).unwrap()
        };
        for (here, given, last) in [
            (root.as_path(), None, &["sonda only"][..]),
            (root, Some(file.as_path()), &[]),
            (root, Some(plain.as_path()), &[]),
        ] {
            let first = from(here, given);
            let own: &[&str] = match given {
                Some(dir) if dir == plain => &["p1", "p2"],
                _ => &[],
            };
            assert_eq!(first.chooser, given.is_none());
            for name in environments {
                let row = row_named(&first, name);
                let opened = picked_from(&first, (here, given), row).unwrap();

                let chapters: &[&str] = if name == "book" { &["b1", "b2"] } else { &[] };
                assert_eq!(
                    row_names(&opened),
                    [chapters, own, &environments, last].concat(),
                    "{given:?} {name}"
                );
                assert_eq!(
                    all_but_the_rows(opened),
                    all_but_the_rows(from(&root.join(name), None)),
                    "{given:?} {name}"
                );
            }
        }

        let begin = (root.as_path(), Some(plain.as_path()));
        let first = from(root, begin.1);
        let away = picked_from(&first, begin, row_named(&first, "file")).unwrap();
        let back = picked_from(&first, begin, row_named(&away, "p2")).unwrap();
        assert_eq!(back.stacks, first.stacks);
        assert_eq!(all_but_the_rows(back), all_but_the_rows(first));
    }

    #[test]
    fn a_pick_takes_the_server_flag_and_the_process_variables_like_a_start_there() {
        let root = five_environments("screen-pick-flags");
        let first = screen_start_with(&root.0, None, flags(None), None, &|_| None).unwrap();
        let row = row_named(&first, "file");
        let given = "http://127.0.0.1:71";
        let of_the_file = "http://127.0.0.1:2";
        for (server, variable, sonda, metrics) in [
            (Some(given), None, Some(given), of_the_file),
            (None, Some("SONDA_SERVER_URL"), Some(given), of_the_file),
            (None, Some("METRICS_URL"), None, given),
        ] {
            let process = |name: &str| (variable == Some(name)).then(|| given.to_string());

            let opened = picked_start(&root.0, None, flags(server), None, row, &process).unwrap();

            assert_eq!(opened.sonda.server.as_deref(), sonda, "{variable:?}");
            assert_eq!(opened.urls.prometheus, metrics, "{variable:?}");
            let there = root.0.join("file");
            let there = screen_start_with(&there, None, flags(server), None, &process).unwrap();
            assert_eq!(opened.sonda.server, there.sonda.server, "{variable:?}");
            assert_eq!(
                all_but_the_rows(opened),
                all_but_the_rows(there),
                "{variable:?}"
            );
        }
    }

    #[test]
    fn a_pick_of_sonda_only_is_a_start_with_no_lab_on_its_scenarios() {
        let root = five_environments("screen-pick-sonda");
        fs::write(root.0.join(".env"), "SONDA_SERVER_URL=http://127.0.0.1:9\n").unwrap();
        let begin = (root.0.as_path(), None);
        let first = screen_start_with(&root.0, None, flags(None), None, &|_| None).unwrap();
        let away = picked_from(&first, begin, row_named(&first, "file")).unwrap();

        for from in [&first, &away] {
            let sonda = picked_from(&first, begin, row_named(from, "sonda only")).unwrap();

            assert!(sonda.lab.is_none() && !sonda.chooser);
            assert_eq!(sonda.stacks, first.stacks);
            let as_first = nobs_tui::Start {
                chooser: true,
                ..sonda.clone()
            };
            assert_eq!(all_but_the_rows(as_first), all_but_the_rows(first.clone()));
            let model = nobs_tui::Shell::new(sonda);
            assert_eq!(model.focus(), nobs_tui::Focus::Tabs);
            assert_eq!(model.tab(), nobs_tui::Tab::Sonda);
            let address = model.sonda_address(model.selected_stack());
            assert_eq!(address, "http://127.0.0.1:9");
        }
    }

    #[test]
    fn a_pick_whose_folder_changed_gives_the_reason() {
        let root = five_environments("screen-pick-fails");
        let first = screen_start_with(&root.0, None, flags(None), None, &|_| None).unwrap();
        let reason =
            |name: &str| picked_from(&first, (&root.0, None), row_named(&first, name)).unwrap_err();

        fs::write(root.0.join("file/.env"), "=x\n").unwrap();
        fs::write(root.0.join("external/nobs.toml"), "kind = \"lab\"\n").unwrap();
        fs::remove_file(root.0.join("infrahub/nobs.toml")).unwrap();

        assert!(reason("file").ends_with(".env: line 1: empty key"));
        assert!(reason("external").contains("nobs.toml: kind: no longer used"));
        assert_eq!(
            reason("infrahub"),
            format!("no environment at {}", root.0.join("infrahub").display())
        );
    }

    const TEST_PASSWORD: &str = "nobs-t-not-a-secret";

    fn device_lab() -> (PathBuf, Vec<TopologyNode>) {
        let topology = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/device-lab/containerlab/lab.clab.yml");
        let nodes = lab::topology_nodes(&fs::read_to_string(&topology).unwrap()).unwrap();
        (topology, nodes)
    }

    fn set_credential(name: &str, value: Option<&str>) {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }

    fn set_credentials() {
        set_credential("NETWORK_AGENT_USER", Some("admin"));
        set_credential("NETWORK_AGENT_PASSWORD", Some(TEST_PASSWORD));
    }

    fn answer(code: i32, stdout: &str, stderr: &str) -> Output {
        Output {
            code,
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
        }
    }

    fn call(host: &str, command: &str) -> (String, String) {
        (host.to_string(), command.to_string())
    }

    fn passed(output: &Output) -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = pass_through(output, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn a_node_name_reaches_the_transport_as_its_container_and_an_unknown_name_calls_nothing() {
        set_credentials();
        let (topology, nodes) = device_lab();
        let transport = FakeTransport::answering(Ok(answer(0, "", "")));

        device_answer("nobs-t-srl1", None, &topology, &nodes, &transport).unwrap();

        let calls = transport.calls();
        assert_eq!(calls, [call("clab-nobs-t-dev-nobs-t-srl1", "info flat")]);
        assert!(!format!("{calls:?}").contains(TEST_PASSWORD));

        let unknown = FakeTransport::answering(Ok(answer(0, "", "")));
        let result = device_answer("nobs-t-srl9", None, &topology, &nodes, &unknown);
        assert_eq!(result, Err(device::Error::NotANode(topology.clone())));
        assert!(unknown.calls().is_empty());
        assert!(!format!("{result:?}").contains(TEST_PASSWORD));
    }

    #[test]
    fn a_missing_or_empty_credential_is_missing_credentials_and_calls_nothing() {
        let (topology, nodes) = device_lab();
        for (case, (user, password)) in [
            (None, Some(TEST_PASSWORD)),
            (Some("admin"), None),
            (Some(""), Some(TEST_PASSWORD)),
            (Some("admin"), Some("")),
        ]
        .into_iter()
        .enumerate()
        {
            set_credential("NETWORK_AGENT_USER", user);
            set_credential("NETWORK_AGENT_PASSWORD", password);
            let transport = FakeTransport::answering(Ok(answer(0, "Hostname : srl1\n", "")));

            let result = device_answer("nobs-t-srl1", None, &topology, &nodes, &transport);

            assert_eq!(
                result,
                Err(device::Error::MissingCredentials),
                "case {case}"
            );
            assert!(transport.calls().is_empty(), "case {case}");
            assert!(!format!("{result:?}").contains(TEST_PASSWORD));
        }
    }

    #[test]
    fn fetch_gives_the_recorded_answer_whole_and_pass_through_writes_it_whole_with_code_0() {
        set_credentials();
        let (topology, nodes) = device_lab();
        let recorded = answer(
            0,
            "set / acl acl-filter cpm type ipv4 statistics-per-entry true\nset / acl acl-filter cpm type ipv4 entry 10 match ipv4 protocol icmp\n",
            "",
        );
        let transport = FakeTransport::answering(Ok(recorded.clone()));

        let output = device_answer("nobs-t-srl2", None, &topology, &nodes, &transport).unwrap();

        assert_eq!(output, recorded);
        assert_eq!(
            transport.calls(),
            [call("clab-nobs-t-dev-nobs-t-srl2", "info flat")]
        );
        let (code, out, err) = passed(&output);
        assert_eq!(code, 0);
        assert_eq!(out, recorded.stdout);
        assert_eq!(err, "");
        assert!(!out.contains(TEST_PASSWORD));
    }

    #[test]
    fn run_hands_the_command_as_one_text_and_passes_stdout_stderr_and_the_code_through() {
        set_credentials();
        let (topology, nodes) = device_lab();
        let parsing = "Parsing error: Unknown token 'nonsense'. Options are [...]\n";
        let transport = FakeTransport::answering(Ok(answer(1, "Hostname : srl1\n", parsing)));

        let output = device_answer(
            "nobs-t-srl1",
            Some("show version"),
            &topology,
            &nodes,
            &transport,
        )
        .unwrap();

        assert_eq!(
            transport.calls(),
            [call("clab-nobs-t-dev-nobs-t-srl1", "show version")]
        );
        let (code, out, err) = passed(&output);
        assert_eq!(code, 1);
        assert_eq!(out, "Hostname : srl1\n");
        assert_eq!(err, parsing);
        assert!(!out.contains(TEST_PASSWORD) && !err.contains(TEST_PASSWORD));
    }

    #[test]
    fn a_kind_without_a_driver_is_no_driver_for_fetch_and_run_and_calls_nothing() {
        set_credentials();
        let (topology, nodes) = device_lab();
        for asked in [None, Some("show version")] {
            let transport = FakeTransport::answering(Ok(answer(0, "", "")));

            let result = device_answer("nobs-t-ceos1", asked, &topology, &nodes, &transport);

            assert_eq!(
                result,
                Err(device::Error::NoDriver("ceos".into())),
                "{asked:?}"
            );
            assert!(transport.calls().is_empty(), "{asked:?}");
        }
    }

    fn login_lab(name: &str, env: &str, setup_env: &str) -> Scratch {
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/device-lab");
        let lab = Scratch::new(name);
        fs::copy(fixture.join("nobs.toml"), lab.0.join("nobs.toml")).unwrap();
        fs::create_dir_all(lab.0.join("containerlab")).unwrap();
        fs::copy(
            fixture.join("containerlab/lab.clab.yml"),
            lab.0.join("containerlab/lab.clab.yml"),
        )
        .unwrap();
        fs::write(lab.0.join(".env"), env).unwrap();
        fs::write(lab.0.join(".setup.env"), setup_env).unwrap();
        lab
    }

    #[test]
    fn the_command_finds_a_login_exactly_when_the_screen_lookup_finds_one() {
        for (case, (user, env, setup_env)) in [
            (Some("nobs-t-x"), "NETWORK_AGENT_USER=\n", ""),
            (Some("  "), "NETWORK_AGENT_USER=nobs-t-x\n", ""),
            (Some(""), "", "NETWORK_AGENT_USER=nobs-t-x\n"),
            (Some(" \t"), "", ""),
            (None, "NETWORK_AGENT_USER=\"  \"\n", ""),
            (
                None,
                "NETWORK_AGENT_USER=\n",
                "NETWORK_AGENT_USER=nobs-t-x\n",
            ),
            (
                None,
                "NETWORK_AGENT_USER=nobs-t-x\n",
                "NETWORK_AGENT_USER=\n",
            ),
            (None, "", ""),
        ]
        .into_iter()
        .enumerate()
        {
            let lab = login_lab(&format!("device-login-{case}"), env, setup_env);
            set_credential(device::USER, user);
            set_credential(device::PASSWORD, Some(TEST_PASSWORD));
            let start = screen_start(&lab.0, None, flags(None)).unwrap();
            let screen =
                (start.login)(device::USER).is_some() && (start.login)(device::PASSWORD).is_some();
            let transport = FakeTransport::answering(Ok(answer(0, "", "")));

            remove_blank_variables(&[device::USER, device::PASSWORD]);
            run_device(
                DeviceCommand::Fetch {
                    name: "nobs-t-srl1".to_string(),
                },
                Some(&lab.0),
                &transport,
                || None,
            );

            assert_eq!(!transport.calls().is_empty(), screen, "case {case}");
        }
    }

    #[test]
    fn the_screen_lookup_takes_the_shell_user_before_the_env_file_user() {
        let lab = login_lab(
            "device-login-shell-first",
            "NETWORK_AGENT_USER=nobs-t-y\n",
            "",
        );
        set_credential(device::USER, Some("nobs-t-x"));
        set_credential(device::PASSWORD, None);

        let start = screen_start(&lab.0, None, flags(None)).unwrap();

        assert_eq!((start.login)(device::USER).as_deref(), Some("nobs-t-x"));
        assert_eq!((start.login)(device::PASSWORD), None);
    }

    fn fake_terminal() -> Box<dyn Terminal> {
        Box::new(FakeTerminal {
            kind: "xterm-256color".to_string(),
            size: Arc::new(Mutex::new((80, 24))),
            keys: Some(Box::new(io::empty())),
            screen: Box::new(io::sink()),
        })
    }

    fn shell(name: &str) -> DeviceCommand {
        DeviceCommand::Shell {
            name: name.to_string(),
        }
    }

    #[test]
    fn the_shell_refuses_what_run_refuses_with_the_same_error_and_calls_nothing() {
        let (topology, nodes) = device_lab();
        for (name, login) in [
            ("nobs-t-srl9", Some(TEST_PASSWORD)),
            ("nobs-t-ceos1", Some(TEST_PASSWORD)),
            ("nobs-t-srl1", None),
        ] {
            set_credential(device::USER, Some("nobs-t-x"));
            set_credential(device::PASSWORD, login);
            let (ran, shelled) = (
                FakeTransport::answering(Ok(answer(0, "", ""))),
                FakeTransport::answering(Ok(answer(0, "", ""))),
            );

            let run = device_answer(name, Some("show version"), &topology, &nodes, &ran);
            let shell = device_shell(name, &topology, &nodes, &shelled, fake_terminal());

            assert!(run.is_err(), "{name}");
            assert_eq!(shell.unwrap_err(), run.unwrap_err(), "{name}");
            assert!(
                ran.calls().is_empty() && shelled.calls().is_empty(),
                "{name}"
            );
        }

        set_credentials();
        let folder = environment_scratch("device-shell-environment", false, None);
        for command in [
            DeviceCommand::Run {
                name: "nobs-t-srl1".to_string(),
                command: "show version".to_string(),
            },
            shell("nobs-t-srl1"),
        ] {
            let transport = FakeTransport::answering(Ok(answer(0, "", "")));

            let code = run_device(command, Some(&folder.0), &transport, || {
                Some(fake_terminal())
            });

            assert_eq!(code, 1);
            assert!(transport.calls().is_empty());
        }
    }

    #[test]
    fn the_shell_without_a_terminal_returns_1_and_calls_nothing() {
        set_credentials();
        let lab = login_lab("device-shell-no-terminal", "", "");
        let transport = FakeTransport::answering(Ok(answer(0, "", "")));

        let code = run_device(shell("nobs-t-srl1"), Some(&lab.0), &transport, || None);

        assert_eq!(code, 1);
        assert!(transport.calls().is_empty());

        let code = run_device(shell("nobs-t-srl1"), Some(&lab.0), &transport, || {
            Some(fake_terminal())
        });

        assert_eq!(code, 0);
        assert_eq!(
            transport.calls(),
            [call("clab-nobs-t-dev-nobs-t-srl1", "xterm-256color")]
        );
    }

    const CHECK_TEMPLATE: &str =
        "set / system name host-name {{ name }}\nset / interface mgmt0 admin-state enable\n";

    fn check_lab(name: &str, nodes: &[(&str, &str)], unknown: &[&str]) -> Scratch {
        let lab = login_lab(name, "", "");
        let topology: String = nodes
            .iter()
            .map(|(node, kind)| format!("    {node}:\n      kind: {kind}\n"))
            .collect();
        let vars: String = nodes
            .iter()
            .filter(|(node, _)| !unknown.contains(node))
            .map(|(node, _)| format!("  {node}:\n    role: nobs-t-leaf\n"))
            .collect();
        fs::write(
            lab.0.join("containerlab/lab.clab.yml"),
            format!("name: nobs-t-dev\ntopology:\n  nodes:\n{topology}"),
        )
        .unwrap();
        fs::write(
            lab.0.join("containerlab/lab_vars.yml"),
            format!("nodes:\n{vars}"),
        )
        .unwrap();
        let settings = fs::read_to_string(lab.0.join("nobs.toml")).unwrap();
        fs::write(
            lab.0.join("nobs.toml"),
            settings.replace("lab.clab.yml", "lab_vars.yml"),
        )
        .unwrap();
        fs::create_dir_all(lab.0.join("templates")).unwrap();
        fs::write(lab.0.join("templates/srl.j2"), CHECK_TEMPLATE).unwrap();
        lab
    }

    fn container(node: &str) -> String {
        format!("clab-nobs-t-dev-{node}")
    }

    fn synced(node: &str) -> Result<Output, device::Error> {
        Ok(answer(
            0,
            &format!(
                "set / system name host-name {node}\nset / interface mgmt0 admin-state enable\nset / nobs-t-extra on\n"
            ),
            "",
        ))
    }

    fn lacking() -> Result<Output, device::Error> {
        Ok(answer(0, "set / interface mgmt0 admin-state disable\n", ""))
    }

    fn unreachable(node: &str) -> Result<Output, device::Error> {
        Err(device::Error::Unreachable {
            host: container(node),
            reason: "connection refused".to_string(),
        })
    }

    fn per_node(answers: Vec<(&str, Result<Output, device::Error>)>) -> FakeTransport {
        FakeTransport::per_host(
            answers
                .into_iter()
                .map(|(node, answer)| (container(node), answer))
                .collect(),
        )
    }

    fn fetched(nodes: &[&str]) -> Vec<(String, String)> {
        nodes
            .iter()
            .map(|node| call(&container(node), "info flat"))
            .collect()
    }

    fn checked(
        lab: &Path,
        transport: &FakeTransport,
        save: Option<&Path>,
    ) -> (i32, String, String) {
        let located = locate(lab, None).unwrap();
        let (_, nodes) = device_nodes(&located).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = check_devices(
            &nodes,
            &|node| node_intended(&located, node),
            transport,
            save,
            &mut out,
            &mut err,
        );
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    fn check_command(lab: &Path, transport: &FakeTransport, save: Option<PathBuf>) -> i32 {
        run_device(DeviceCommand::Check { save }, Some(lab), transport, || None)
    }

    #[test]
    fn a_device_that_does_not_answer_stops_no_other_and_the_first_and_the_last_of_a_second_kind_get_their_lines(
    ) {
        set_credentials();
        let lab = check_lab(
            "check-unreachable",
            &[
                ("nobs-t-srl1", "nokia_srlinux"),
                ("nobs-t-srl2", "nokia_srlinux"),
                ("nobs-t-srl3", "srl"),
                ("nobs-t-srl4", "srl"),
            ],
            &[],
        );
        let transport = per_node(vec![
            ("nobs-t-srl1", synced("nobs-t-srl1")),
            ("nobs-t-srl2", unreachable("nobs-t-srl2")),
            ("nobs-t-srl3", lacking()),
            ("nobs-t-srl4", synced("nobs-t-srl4")),
        ]);

        let (code, out, err) = checked(&lab.0, &transport, None);

        assert_eq!(
            out,
            "nobs-t-srl1  in sync\n\
             nobs-t-srl2  failed: cannot reach clab-nobs-t-dev-nobs-t-srl2: connection refused\n\
             nobs-t-srl3  2 missing\n\
             nobs-t-srl4  in sync\n"
        );
        assert_eq!(err, "");
        assert_eq!(code, 1);
        assert_eq!(
            transport.calls(),
            fetched(&["nobs-t-srl1", "nobs-t-srl2", "nobs-t-srl3", "nobs-t-srl4"])
        );
    }

    #[test]
    fn a_mixed_lab_prints_each_kind_of_line_padded_to_the_longest_name_and_nothing_on_stderr() {
        set_credentials();
        let lab = check_lab(
            "check-mixed",
            &[
                ("a-srl", "srl"),
                ("nobs-t-ceos1", "ceos"),
                ("nobs-t-leaf10", "srl"),
                ("nobs-t-srl1", "nokia_srlinux"),
                ("nobs-t-srl9", "srl"),
            ],
            &["nobs-t-srl9"],
        );
        let transport = per_node(vec![
            ("a-srl", synced("a-srl")),
            ("nobs-t-leaf10", lacking()),
            ("nobs-t-srl1", Err(device::Error::NoAnswer)),
        ]);

        let (code, out, err) = checked(&lab.0, &transport, None);

        assert_eq!(
            out,
            "a-srl          in sync\n\
             nobs-t-ceos1   not checked: no template for kind ceos: expected templates/ceos.j2\n\
             nobs-t-leaf10  2 missing\n\
             nobs-t-srl1    failed: no answer in 10 seconds\n\
             nobs-t-srl9    no intended text: device nobs-t-srl9 not found in the source of truth.\n"
        );
        assert_eq!(err, "");
        assert_eq!(code, 1);
        assert_eq!(
            transport.calls(),
            fetched(&["a-srl", "nobs-t-leaf10", "nobs-t-srl1"])
        );
    }

    #[test]
    fn the_command_ends_with_0_only_when_every_checked_device_is_in_sync() {
        set_credentials();
        let srl = [
            ("nobs-t-srl1", "nokia_srlinux"),
            ("nobs-t-srl2", "srl"),
            ("nobs-t-srl3", "srl"),
        ];
        let with_linux = [
            ("nobs-t-linux1", "linux"),
            ("nobs-t-srl1", "nokia_srlinux"),
            ("nobs-t-srl2", "srl"),
        ];
        let in_sync = || {
            vec![
                ("nobs-t-srl1", synced("nobs-t-srl1")),
                ("nobs-t-srl2", synced("nobs-t-srl2")),
                ("nobs-t-srl3", synced("nobs-t-srl3")),
            ]
        };
        let second = |answer| {
            let mut answers = in_sync();
            answers[1].1 = answer;
            answers
        };
        let cases = [
            (
                "all-in-sync",
                check_lab("check-exit-1", &srl, &[]),
                in_sync(),
                0,
            ),
            (
                "no-template",
                check_lab("check-exit-2", &with_linux, &[]),
                in_sync(),
                0,
            ),
            (
                "differs",
                check_lab("check-exit-3", &srl, &[]),
                second(lacking()),
                1,
            ),
            (
                "failed",
                check_lab("check-exit-4", &srl, &[]),
                second(unreachable("nobs-t-srl2")),
                1,
            ),
            (
                "no-intended-text",
                check_lab("check-exit-5", &srl, &["nobs-t-srl2"]),
                in_sync(),
                1,
            ),
        ];
        for (case, lab, answers, code) in cases {
            assert_eq!(
                check_command(&lab.0, &per_node(answers), None),
                code,
                "{case}"
            );
        }
    }

    #[test]
    fn a_refused_login_on_the_second_device_stops_the_check_and_the_rest_are_not_tried() {
        set_credentials();
        let lab = check_lab(
            "check-refused",
            &[
                ("nobs-t-srl1", "nokia_srlinux"),
                ("nobs-t-srl2", "nokia_srlinux"),
                ("nobs-t-srl3", "srl"),
                ("nobs-t-srl4", "srl"),
            ],
            &[],
        );
        let transport = per_node(vec![
            ("nobs-t-srl1", synced("nobs-t-srl1")),
            ("nobs-t-srl2", Err(device::Error::AuthenticationFailed)),
            ("nobs-t-srl3", synced("nobs-t-srl3")),
            ("nobs-t-srl4", synced("nobs-t-srl4")),
        ]);

        let (code, out, err) = checked(&lab.0, &transport, None);

        assert_eq!(
            out,
            "nobs-t-srl1  in sync\n\
             nobs-t-srl2  failed: authentication failed\n\
             nobs-t-srl3  not tried\n\
             nobs-t-srl4  not tried\n"
        );
        assert_eq!(err, "");
        assert_eq!(code, 1);
        assert_eq!(transport.calls(), fetched(&["nobs-t-srl1", "nobs-t-srl2"]));
    }

    #[test]
    fn no_line_of_a_configuration_reaches_stdout_or_stderr_and_with_save_only_the_config_file_holds_it(
    ) {
        set_credentials();
        let nodes = [
            ("nobs-t-srl1", "nokia_srlinux"),
            ("nobs-t-srl2", "srl"),
            ("nobs-t-srl3", "srl"),
        ];
        let secret = "set / system aaa authentication admin-user password $y$nobs-t-hash\nset / nobs-t-sentinel on\n";
        let answered = |node: &str| {
            synced(node).map(|output| answer(0, &format!("{}{secret}", output.stdout), ""))
        };
        let transport = || {
            per_node(
                nodes
                    .iter()
                    .map(|(node, _)| (*node, answered(node)))
                    .collect(),
            )
        };
        let clean = |text: &str| {
            for word in ["nobs-t-sentinel", "password", "hash", "nobs-t-extra"] {
                assert!(!text.contains(word), "{word}: {text}");
            }
        };

        let lab = check_lab("check-secret", &nodes, &[]);
        let (code, out, err) = checked(&lab.0, &transport(), None);
        assert_eq!(code, 0);
        clean(&out);
        clean(&err);

        let saved = check_lab("check-secret-saved", &nodes, &[]);
        let folder = saved.0.join("check");
        let (code, out, err) = checked(&saved.0, &transport(), Some(&folder));
        assert_eq!(code, 0);
        clean(&out);
        clean(&err);
        let config = fs::read_to_string(folder.join("nobs-t-srl1.config")).unwrap();
        assert!(config.contains("set / nobs-t-sentinel on"), "{config}");
        assert!(config.contains("password $y$nobs-t-hash"), "{config}");
    }

    #[test]
    fn save_on_an_existing_folder_says_cannot_make_and_touches_no_device() {
        set_credentials();
        let lab = check_lab(
            "check-folder-exists",
            &[
                ("nobs-t-srl1", "nokia_srlinux"),
                ("nobs-t-srl2", "srl"),
                ("nobs-t-srl3", "srl"),
            ],
            &[],
        );
        let folder = lab.0.join("check");
        fs::create_dir(&folder).unwrap();
        let transport = per_node(vec![
            ("nobs-t-srl1", synced("nobs-t-srl1")),
            ("nobs-t-srl2", synced("nobs-t-srl2")),
            ("nobs-t-srl3", synced("nobs-t-srl3")),
        ]);

        let (code, out, err) = checked(&lab.0, &transport, Some(&folder));

        assert_eq!(code, 1);
        assert_eq!(out, "");
        assert_eq!(
            err,
            format!(
                "nobs: cannot make {}: File exists (os error 17)\n",
                folder.display()
            )
        );
        assert!(transport.calls().is_empty());
        assert_eq!(check_command(&lab.0, &transport, Some(folder)), 1);
        assert!(transport.calls().is_empty());
    }

    #[test]
    fn save_writes_a_private_config_per_answer_and_an_error_per_failure_in_a_private_folder() {
        use std::os::unix::fs::PermissionsExt;

        set_credentials();
        let lab = check_lab(
            "check-save",
            &[
                ("nobs-t-ceos1", "ceos"),
                ("nobs-t-srl1", "nokia_srlinux"),
                ("nobs-t-srl2", "srl"),
                ("nobs-t-srl3", "srl"),
            ],
            &[],
        );
        let folder = lab.0.join("check");
        let transport = per_node(vec![
            ("nobs-t-srl1", synced("nobs-t-srl1")),
            ("nobs-t-srl2", unreachable("nobs-t-srl2")),
            ("nobs-t-srl3", lacking()),
        ]);

        assert_eq!(check_command(&lab.0, &transport, Some(folder.clone())), 1);

        let mut names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "nobs-t-srl1.config",
                "nobs-t-srl2.error",
                "nobs-t-srl3.config"
            ]
        );
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!(
            read("nobs-t-srl1.config"),
            synced("nobs-t-srl1").unwrap().stdout
        );
        assert_eq!(
            read("nobs-t-srl2.error"),
            "cannot reach clab-nobs-t-dev-nobs-t-srl2: connection refused"
        );
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        for name in &names {
            assert_eq!(mode(&folder.join(name)), 0o600, "{name}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_saved_says_cannot_make_its_path_the_check_goes_on_and_ends_with_1() {
        set_credentials();
        let lab = check_lab(
            "check-save-fails",
            &[
                ("nobs-t-srl1", "nokia_srlinux"),
                ("nobs-t-srl2/nobs-t-sub", "srl"),
                ("nobs-t-srl3", "srl"),
            ],
            &[],
        );
        let folder = lab.0.join("check");
        let transport = per_node(vec![
            ("nobs-t-srl1", synced("nobs-t-srl1")),
            ("nobs-t-srl2/nobs-t-sub", synced("nobs-t-srl2/nobs-t-sub")),
            ("nobs-t-srl3", synced("nobs-t-srl3")),
        ]);

        let (code, out, err) = checked(&lab.0, &transport, Some(&folder));

        assert_eq!(
            out,
            "nobs-t-srl1             in sync\n\
             nobs-t-srl2/nobs-t-sub  in sync\n\
             nobs-t-srl3             in sync\n"
        );
        assert_eq!(
            err,
            format!(
                "nobs: cannot make {}: No such file or directory (os error 2)\n",
                folder.join("nobs-t-srl2/nobs-t-sub.config").display()
            )
        );
        assert_eq!(code, 1);
        assert!(folder.join("nobs-t-srl3.config").exists());
    }

    struct PushThenFetch {
        session: FakeTransport,
        fetch: FakeTransport,
    }

    impl Transport for PushThenFetch {
        fn run(
            &self,
            host: &str,
            credentials: &Credentials,
            command: &str,
        ) -> Result<Output, device::Error> {
            self.fetch.run(host, credentials, command)
        }

        fn shell(
            &self,
            host: &str,
            _credentials: &Credentials,
            _terminal: &mut dyn Terminal,
        ) -> Result<i32, device::Error> {
            panic!("a push opened a shell on {host}");
        }

        fn send(
            &self,
            host: &str,
            credentials: &Credentials,
            lines: &[String],
        ) -> Result<Output, device::Error> {
            self.session.send(host, credentials, lines)
        }
    }

    fn push_then_fetch(
        session: Result<Output, device::Error>,
        fetch: Result<Output, device::Error>,
    ) -> PushThenFetch {
        PushThenFetch {
            session: FakeTransport::answering(session),
            fetch: FakeTransport::answering(fetch),
        }
    }

    fn taken() -> Result<Output, device::Error> {
        Ok(answer(0, "nobs-t-answer-out\n", "nobs-t-answer-err\n"))
    }

    fn push_lab(name: &str) -> Scratch {
        check_lab(name, &[("nobs-t-srl1", "nokia_srlinux")], &[])
    }

    fn srl_sent<'a>(lines: impl IntoIterator<Item = &'a str>) -> String {
        let driver = device::driver("nokia_srlinux").unwrap();
        driver
            .open
            .iter()
            .copied()
            .chain(lines)
            .chain([driver.commit])
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn srl1_session() -> Vec<(String, String)> {
        let sent = srl_sent([
            "set / system name host-name nobs-t-srl1",
            "set / interface mgmt0 admin-state enable",
        ]);
        vec![call(&container("nobs-t-srl1"), &sent)]
    }

    fn pushed_with(
        lab: &Path,
        name: &str,
        transport: &dyn Transport,
        save: Option<&Path>,
    ) -> (i32, String, String) {
        let located = locate(lab, None).unwrap();
        let (topology, nodes) = device_nodes(&located).unwrap();
        let node = topology_node(name, &topology, &nodes).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = push_device(
            node,
            transport,
            &|node| node_intended(&located, node),
            save,
            &mut out,
            &mut err,
        );
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    fn saved_names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_taken_push_prints_the_answer_the_count_and_the_line_of_the_fetch_after_it_and_ends_by_that_fetch(
    ) {
        set_credentials();
        let cases = [
            (synced("nobs-t-srl1"), "in sync", 0, "nobs-t-srl1.config"),
            (
                Ok(answer(0, "set / system name host-name nobs-t-srl1\n", "")),
                "1 missing",
                3,
                "nobs-t-srl1.config",
            ),
            (
                Err(device::Error::NoAnswer),
                "failed: no answer in 10 seconds",
                3,
                "nobs-t-srl1.error",
            ),
        ];
        for (case, (fetch, words, exit, file)) in cases.into_iter().enumerate() {
            let lab = push_lab(&format!("push-taken-{case}"));
            let folder = lab.0.join("check");
            let transport = push_then_fetch(taken(), fetch);

            let (code, out, err) = pushed_with(&lab.0, "nobs-t-srl1", &transport, Some(&folder));

            assert_eq!(
                out,
                format!("nobs-t-answer-out\nnobs-t-srl1  pushed 2 lines\nnobs-t-srl1  {words}\n"),
                "case {case}"
            );
            assert_eq!(err, "nobs-t-answer-err\n", "case {case}");
            assert_eq!(code, exit, "case {case}");
            assert_eq!(transport.session.calls(), srl1_session(), "case {case}");
            assert_eq!(
                transport.fetch.calls(),
                fetched(&["nobs-t-srl1"]),
                "case {case}"
            );
            assert_eq!(saved_names(&folder), [file], "case {case}");
        }
    }

    #[test]
    fn a_refused_push_passes_the_device_words_through_says_as_before_and_fetches_nothing() {
        set_credentials();
        let lab = push_lab("push-refused");
        let folder = lab.0.join("check");
        let transport = push_then_fetch(
            Ok(answer(1, "nobs-t-answer-out\n", "Error: refused\n")),
            synced("nobs-t-srl1"),
        );

        let (code, out, err) = pushed_with(&lab.0, "nobs-t-srl1", &transport, Some(&folder));

        assert_eq!(out, "nobs-t-answer-out\n");
        assert_eq!(
            err,
            "Error: refused\nnobs: push nobs-t-srl1: the device refused the push; its configuration is as before\n"
        );
        assert_eq!(code, 1);
        assert_eq!(transport.session.calls(), srl1_session());
        assert!(transport.fetch.calls().is_empty());
        assert!(!folder.exists());
    }

    #[test]
    fn a_session_that_broke_after_the_lines_went_out_says_not_known_fetches_nothing_and_ends_with_3(
    ) {
        set_credentials();
        let lab = push_lab("push-not-known");
        let folder = lab.0.join("check");
        let transport = push_then_fetch(Err(device::Error::NoAnswer), synced("nobs-t-srl1"));

        let (code, out, err) = pushed_with(&lab.0, "nobs-t-srl1", &transport, Some(&folder));

        assert_eq!(out, "");
        assert_eq!(
            err,
            "nobs: ssh nobs-t-srl1: no answer in 10 seconds\n\
             nobs: push nobs-t-srl1: not known whether the device took the push; run nobs device check\n"
        );
        assert_eq!(code, 3);
        assert_eq!(transport.session.calls(), srl1_session());
        assert!(transport.fetch.calls().is_empty());
        assert!(!folder.exists());
    }

    #[test]
    fn a_refused_login_or_a_device_that_is_down_gives_the_ssh_line_and_fetches_nothing() {
        set_credentials();
        for (case, (session, line)) in [
            (
                Err(device::Error::AuthenticationFailed),
                "nobs: ssh nobs-t-srl1: authentication failed\n",
            ),
            (
                unreachable("nobs-t-srl1"),
                "nobs: ssh nobs-t-srl1: cannot reach clab-nobs-t-dev-nobs-t-srl1: connection refused\n",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let lab = push_lab(&format!("push-no-session-{case}"));
            let folder = lab.0.join("check");
            let transport = push_then_fetch(session, synced("nobs-t-srl1"));

            let (code, out, err) = pushed_with(&lab.0, "nobs-t-srl1", &transport, Some(&folder));

            assert_eq!((code, out.as_str(), err.as_str()), (1, "", line), "case {case}");
            assert!(transport.fetch.calls().is_empty(), "case {case}");
            assert!(!folder.exists(), "case {case}");
        }
    }

    #[test]
    fn a_kind_with_a_template_and_no_driver_is_the_no_driver_line_never_asked_and_sends_nothing() {
        set_credentials();
        let lab = check_lab("push-no-driver", &[("x1", "ceos")], &[]);
        fs::write(lab.0.join("templates/ceos.j2"), CHECK_TEMPLATE).unwrap();
        let transport = push_then_fetch(taken(), synced("x1"));

        let (code, out, err) = pushed_with(&lab.0, "x1", &transport, None);

        assert_eq!(
            (code, out.as_str(), err.as_str()),
            (1, "", "nobs: ssh x1: no driver for the kind ceos yet\n")
        );
        assert!(transport.session.calls().is_empty() && transport.fetch.calls().is_empty());
    }

    #[test]
    fn no_template_an_error_in_the_text_or_an_empty_text_is_not_pushed_never_asked_and_sends_nothing(
    ) {
        set_credentials();
        let lab = check_lab(
            "push-no-text",
            &[("nobs-t-linux1", "linux"), ("nobs-t-srl9", "srl")],
            &["nobs-t-srl9"],
        );
        let empty = push_lab("push-empty-text");
        fs::write(empty.0.join("templates/srl.j2"), "\n  \n").unwrap();
        for (dir, name, line) in [
            (
                &lab.0,
                "nobs-t-linux1",
                "nobs: push nobs-t-linux1: no template for kind linux: expected templates/linux.j2\n",
            ),
            (
                &lab.0,
                "nobs-t-srl9",
                "nobs: push nobs-t-srl9: device nobs-t-srl9 not found in the source of truth.\n",
            ),
            (
                &empty.0,
                "nobs-t-srl1",
                "nobs: push nobs-t-srl1: the intended configuration has no line\n",
            ),
        ] {
            let transport = push_then_fetch(taken(), synced(name));

            let (code, out, err) = pushed_with(dir, name, &transport, None);

            assert_eq!((code, out.as_str(), err.as_str()), (1, "", line), "{name}");
            assert!(
                transport.session.calls().is_empty() && transport.fetch.calls().is_empty(),
                "{name}"
            );
        }
    }

    #[test]
    fn a_save_folder_that_cannot_be_made_is_refused_before_the_text_the_question_or_any_line() {
        set_credentials();
        let lab = check_lab(
            "push-save-refused",
            &[("nobs-t-srl1", "nokia_srlinux"), ("nobs-t-linux1", "linux")],
            &[],
        );
        let exists = lab.0.join("check");
        fs::create_dir(&exists).unwrap();
        let no_parent = lab.0.join("none/check");
        for (case, (name, folder, cause)) in [
            ("nobs-t-srl1", &exists, "File exists (os error 17)"),
            ("nobs-t-linux1", &exists, "File exists (os error 17)"),
            (
                "nobs-t-srl1",
                &no_parent,
                "No such file or directory (os error 2)",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let transport = push_then_fetch(taken(), synced(name));

            let (code, out, err) = pushed_with(&lab.0, name, &transport, Some(folder));

            assert_eq!(
                (code, out.as_str(), err),
                (
                    1,
                    "",
                    format!("nobs: cannot make {}: {cause}\n", folder.display())
                ),
                "case {case}"
            );
            assert!(
                transport.session.calls().is_empty() && transport.fetch.calls().is_empty(),
                "case {case}"
            );
        }
        assert!(exists.is_dir());
    }

    #[test]
    fn a_push_whose_save_folder_cannot_be_made_leaves_the_disk_as_it_was() {
        set_credentials();
        let lab = push_lab("push-save-untouched");
        fs::create_dir(lab.0.join("check")).unwrap();
        fs::write(lab.0.join("check/nobs-t-mine"), "nobs-t-kept\n").unwrap();
        for folder in [lab.0.join("check"), lab.0.join("none/check")] {
            let before = listing(&lab.0);
            let transport = push_then_fetch(taken(), synced("nobs-t-srl1"));

            let (code, ..) = pushed_with(&lab.0, "nobs-t-srl1", &transport, Some(&folder));

            assert_eq!(code, 1, "{}", folder.display());
            assert_eq!(listing(&lab.0), before, "{}", folder.display());
        }
    }

    #[test]
    fn every_end_of_a_push_before_a_line_is_sent_removes_the_save_folder_it_made() {
        set_credentials();
        let lab = check_lab(
            "push-save-removed",
            &[
                ("nobs-t-srl1", "nokia_srlinux"),
                ("nobs-t-linux1", "linux"),
                ("nobs-t-srl9", "srl"),
                ("x1", "ceos"),
            ],
            &["nobs-t-srl9"],
        );
        fs::write(lab.0.join("templates/ceos.j2"), CHECK_TEMPLATE).unwrap();
        let empty = push_lab("push-save-removed-empty");
        fs::write(empty.0.join("templates/srl.j2"), "\n  \n").unwrap();
        for (dir, name, line) in [
            (
                &lab.0,
                "nobs-t-linux1",
                "nobs: push nobs-t-linux1: no template for kind linux: expected templates/linux.j2\n",
            ),
            (
                &lab.0,
                "nobs-t-srl9",
                "nobs: push nobs-t-srl9: device nobs-t-srl9 not found in the source of truth.\n",
            ),
            (
                &empty.0,
                "nobs-t-srl1",
                "nobs: push nobs-t-srl1: the intended configuration has no line\n",
            ),
            (
                &lab.0,
                "x1",
                "nobs: ssh x1: no driver for the kind ceos yet\n",
            ),
        ] {
            let folder = dir.join("check");
            let transport = push_then_fetch(taken(), synced(name));

            let (code, out, err) = pushed_with(dir, name, &transport, Some(&folder));

            assert_eq!((code, out.as_str(), err.as_str()), (1, "", line), "{name}");
            assert!(!folder.exists(), "{name}");
            assert!(transport.session.calls().is_empty(), "{name}");
        }
    }

    #[test]
    fn a_taken_push_keeps_its_save_folder_also_when_the_file_cannot_be_made() {
        set_credentials();
        let name = "nobs-t-srl2/nobs-t-sub";
        let lab = check_lab("push-save-kept", &[(name, "srl")], &[]);
        let folder = lab.0.join("check");
        let transport = push_then_fetch(taken(), synced(name));

        let (code, out, err) = pushed_with(&lab.0, name, &transport, Some(&folder));

        assert_eq!(
            out,
            format!("nobs-t-answer-out\n{name}  pushed 2 lines\n{name}  in sync\n")
        );
        assert_eq!(
            err,
            format!(
                "nobs-t-answer-err\nnobs: cannot make {}: No such file or directory (os error 2)\n",
                folder.join("nobs-t-srl2/nobs-t-sub.config").display()
            )
        );
        assert_eq!(code, 3);
        assert!(folder.is_dir());
        assert!(saved_names(&folder).is_empty());
    }

    #[test]
    fn the_session_gets_the_lines_of_device_render_in_order_for_each_device_of_the_project() {
        set_credentials();
        let lab = project_lab(
            "push-render",
            &[
                ("expected/lab_vars.yml", "lab_vars.yml"),
                ("expected/lab.clab.yml", "lab.clab.yml"),
            ],
        );
        fs::create_dir_all(lab.0.join("templates")).unwrap();
        fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/project-two-node/templates/srl.j2"),
            lab.0.join("templates/srl.j2"),
        )
        .unwrap();
        let located = locate(&lab.0, None).unwrap();
        let (topology, nodes) = device_nodes(&located).unwrap();
        let mut texts = Vec::new();
        for name in ["nobs-t-srl1", "nobs-t-srl2"] {
            let text = rendered(name, &located, &topology, &nodes).unwrap();
            assert!(intended::lines(&text).count() > 2, "{text}");
            let sent = srl_sent(intended::lines(&text));
            let transport = push_then_fetch(taken(), Ok(answer(0, "", "")));

            pushed_with(&lab.0, name, &transport, None);

            assert_eq!(
                transport.session.calls(),
                [call(&format!("clab-nobs-t-project-{name}"), &sent)],
                "{name}"
            );
            texts.push(text);
        }
        assert_ne!(texts[0], texts[1]);
    }

    #[test]
    fn the_intended_text_is_made_once_for_the_push_and_the_fetch_after_it() {
        set_credentials();
        let lab = push_lab("push-made-once");
        let located = locate(&lab.0, None).unwrap();
        let (topology, nodes) = device_nodes(&located).unwrap();
        let node = topology_node("nobs-t-srl1", &topology, &nodes).unwrap();
        let made = std::cell::Cell::new(0);
        let transport = push_then_fetch(taken(), synced("nobs-t-srl1"));
        let (mut out, mut err) = (Vec::new(), Vec::new());

        let code = push_device(
            node,
            &transport,
            &|node| {
                made.set(made.get() + 1);
                node_intended(&located, node)
            },
            None,
            &mut out,
            &mut err,
        );

        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
        assert_eq!(made.get(), 1);
        assert_eq!(transport.fetch.calls(), fetched(&["nobs-t-srl1"]));
    }

    #[test]
    fn a_push_to_the_second_of_three_devices_reaches_and_fetches_the_second_only() {
        set_credentials();
        let lab = check_lab(
            "push-second",
            &[
                ("nobs-t-srl1", "nokia_srlinux"),
                ("nobs-t-srl2", "srl"),
                ("nobs-t-srl3", "srl"),
            ],
            &[],
        );
        let transport = push_then_fetch(taken(), synced("nobs-t-srl2"));

        let code = run_device(
            DeviceCommand::Push {
                name: "nobs-t-srl2".to_string(),
                save: None,
            },
            Some(&lab.0),
            &transport,
            || None,
        );

        assert_eq!(code, 0);
        let hosts: Vec<String> = transport
            .session
            .calls()
            .into_iter()
            .map(|(host, _)| host)
            .collect();
        assert_eq!(hosts, [container("nobs-t-srl2")]);
        assert_eq!(transport.fetch.calls(), fetched(&["nobs-t-srl2"]));
    }

    #[test]
    fn no_output_of_a_push_holds_a_fetched_line_or_the_password() {
        set_credentials();
        let lab = push_lab("push-secret");
        let fetch = synced("nobs-t-srl1").map(|output| {
            answer(
                0,
                &format!("{}set / nobs-t-sentinel on\n", output.stdout),
                "",
            )
        });
        let transport = push_then_fetch(taken(), fetch);

        let (code, out, err) = pushed_with(&lab.0, "nobs-t-srl1", &transport, None);

        assert_eq!(code, 0, "{err}");
        for text in [&out, &err] {
            for word in ["nobs-t-sentinel", "nobs-t-extra", TEST_PASSWORD] {
                assert!(!text.contains(word), "{word}: {text}");
            }
        }
    }

    #[test]
    fn the_raw_mode_guard_turns_raw_mode_off_after_an_end_an_error_and_a_panic() {
        set_credentials();
        let (topology, nodes) = device_lab();
        let recording = || {
            let log = Rc::new(RefCell::new(Vec::new()));
            let switch = {
                let log = Rc::clone(&log);
                move |on| {
                    log.borrow_mut().push(on);
                    Ok(())
                }
            };
            (log, Box::new(LocalTerminal::new(switch)))
        };

        for answered in [Ok(answer(7, "", "")), Err(device::Error::NoExitStatus)] {
            let (log, terminal) = recording();
            let transport = FakeTransport::answering(answered.clone());

            let ended = device_shell("nobs-t-srl1", &topology, &nodes, &transport, terminal);

            assert_eq!(*log.borrow(), [true, false], "{ended:?}");
            assert_eq!(ended, answered.map(|output| output.code));
        }

        let (log, terminal) = recording();
        let transport = FakeTransport::answering(Ok(answer(0, "", "")));
        let refused = device_shell("nobs-t-srl9", &topology, &nodes, &transport, terminal);
        assert!(refused.is_err());
        assert!(log.borrow().is_empty());

        let (log, mut terminal) = recording();
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _keys = terminal.keys();
            panic!("nobs-t-panic");
        }));
        assert!(unwound.is_err());
        assert_eq!(*log.borrow(), [true, false]);
    }

    #[test]
    fn the_terminal_type_is_term_and_xterm_when_none_or_blank() {
        assert_eq!(
            terminal_type(Some("xterm-256color".to_string())),
            "xterm-256color"
        );
        for term in [None, Some(String::new()), Some(" \t".to_string())] {
            assert_eq!(terminal_type(term.clone()), "xterm", "{term:?}");
        }

        std::env::set_var("TERM", "nobs-t-term");
        assert_eq!(LocalTerminal::new(|_| Ok(())).kind(), "nobs-t-term");
    }

    #[derive(Default)]
    struct Shared(Mutex<Vec<(String, Vec<OsString>)>>);

    impl Runner for Shared {
        fn run(&self, program: &str, args: &[OsString]) -> io::Result<i32> {
            self.0
                .lock()
                .unwrap()
                .push((program.to_string(), args.to_vec()));
            Ok(0)
        }

        fn output(&self, program: &str, _args: &[OsString]) -> io::Result<Output> {
            panic!("{program} asked for its output");
        }
    }

    #[test]
    fn the_screen_asks_sudo_v_on_the_terminal_and_nothing_else() {
        use nobs_tui::Asker;
        let asker = SudoValidate(Shared::default());

        assert_eq!(asker.ask().unwrap(), 0);

        assert_eq!(
            *asker.0 .0.lock().unwrap(),
            [("sudo".to_string(), vec![OsString::from("-v")])]
        );
    }

    #[test]
    fn only_a_typed_y_is_a_yes_to_the_push() {
        assert!(says_yes("y\n"));
        for answer in ["Y\n", "yes\n", "\n", "", "n\n"] {
            assert!(!says_yes(answer), "{answer:?}");
        }
    }

    fn permitted(
        name: &str,
        over_ssh: bool,
        answer: Option<bool>,
    ) -> (Result<(), String>, Vec<String>) {
        let mut asked = Vec::new();
        let result = permit(
            None,
            name,
            over_ssh,
            &|| format!("{name} nobs-t-srl1"),
            false,
            &mut |change| {
                asked.push(change.to_string());
                answer
            },
        );
        (result, asked)
    }

    #[test]
    fn a_no_or_no_answer_to_the_push_question_refuses_and_runs_nothing() {
        for (answer, line) in [(Some(false), "push: not done"), (None, NEEDS_A_YES)] {
            let (result, asked) = permitted("push", true, answer);
            assert_eq!(result, Err(line.to_string()), "{answer:?}");
            assert_eq!(asked, ["push nobs-t-srl1"], "{answer:?}");
        }
    }

    #[test]
    fn a_no_or_no_answer_to_a_flap_over_ssh_refuses_and_a_simulated_flap_asks_nothing() {
        for (answer, line) in [(Some(false), "flap: not done"), (None, NEEDS_A_YES)] {
            let (result, asked) = permitted("flap", true, answer);
            assert_eq!(result, Err(line.to_string()), "{answer:?}");
            assert_eq!(asked, ["flap nobs-t-srl1"], "{answer:?}");
        }
        let (result, asked) = permitted("flap", false, None);
        assert_eq!(result, Ok(()));
        assert!(asked.is_empty());
    }

    #[test]
    fn the_push_and_the_flap_refusals_name_their_own_verb() {
        let (pushed, _) = permitted("push", true, Some(false));
        let (flapped, _) = permitted("flap", true, Some(false));
        assert_eq!(pushed, Err("push: not done".to_string()));
        assert_eq!(flapped, Err("flap: not done".to_string()));
    }

    #[derive(Clone, Default)]
    struct Seen(Rc<RefCell<Vec<u8>>>);

    impl Seen {
        fn text(&self) -> String {
            String::from_utf8(self.0.borrow().clone()).unwrap()
        }
    }

    impl Write for Seen {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct Flapping {
        code: i32,
        out: String,
        err: String,
        waits: Vec<(u64, String)>,
    }

    fn flapped_with(transport: &FakeTransport, node: &str, flap: &Flap) -> Flapping {
        let (_, nodes) = device_lab();
        let node = nodes.iter().find(|found| found.name == node).unwrap();
        let (out, mut err) = (Seen::default(), Vec::new());
        let mut waits = Vec::new();
        let seen = out.clone();
        let code = flap_device(
            node,
            transport,
            flap,
            &mut |delay| waits.push((delay.as_secs(), seen.text())),
            &mut out.clone(),
            &mut err,
        );
        Flapping {
            code,
            out: out.text(),
            err: String::from_utf8(err).unwrap(),
            waits,
        }
    }

    fn srl1_flap(interface: &str, delay: u64, count: u32) -> Flap<'_> {
        Flap {
            interface,
            delay: Duration::from_secs(delay),
            count,
        }
    }

    fn admin_state(state: &str) -> Result<Output, device::Error> {
        Ok(answer(
            0,
            &format!("set / interface ethernet-1/1 admin-state {state}\n"),
            "",
        ))
    }

    fn committed() -> Result<Output, device::Error> {
        Ok(answer(
            0,
            "Commit confirmed (automatic rollback in 20 seconds)\n",
            "",
        ))
    }

    fn back_after_one_flap() -> FakeTransport {
        FakeTransport::in_order(vec![
            admin_state("enable"),
            committed(),
            admin_state("enable"),
        ])
    }

    fn srl1_started(seconds: &str, times: &str) -> String {
        format!(
            "flap started over SSH: nobs-t-srl1 ethernet-1/1 goes down for {seconds}, {times}\n"
        )
    }

    const SRL1_DONE: &str = "flap done: nobs-t-srl1 ethernet-1/1 is back\n";

    #[test]
    fn a_flap_that_worked_prints_a_down_and_a_back_line_on_stdout_for_each_flap_and_ends_with_0() {
        set_credentials();
        let mut answers = vec![admin_state("enable")];
        for _ in 0..3 {
            answers.extend([committed(), admin_state("enable")]);
        }
        let transport = FakeTransport::in_order(answers);

        let flapped = flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-1/1", 20, 3));

        assert_eq!(
            flapped.out,
            srl1_started("20 seconds", "3 times")
                + &"nobs-t-srl1  ethernet-1/1 down for 20 seconds\nnobs-t-srl1  ethernet-1/1 back\n"
                    .repeat(3) + SRL1_DONE
        );
        assert_eq!(flapped.err, "");
        assert_eq!(flapped.code, 0);
        assert_eq!(transport.calls().len(), 7);
    }

    #[test]
    fn a_delay_of_one_second_says_1_second_in_the_down_line() {
        set_credentials();
        let transport = back_after_one_flap();

        let flapped = flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-1/1", 1, 1));

        assert_eq!(
            flapped.out,
            format!("{}nobs-t-srl1  ethernet-1/1 down for 1 second\nnobs-t-srl1  ethernet-1/1 back\n{SRL1_DONE}", srl1_started("1 second", "1 time"))
        );
        assert_eq!(flapped.code, 0);
    }

    #[test]
    fn the_down_line_is_on_stdout_before_the_wait_of_the_delay_returns() {
        set_credentials();
        let transport = back_after_one_flap();

        let flapped = flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-1/1", 20, 1));

        assert_eq!(
            flapped.waits,
            [(
                20,
                format!(
                    "{}nobs-t-srl1  ethernet-1/1 down for 20 seconds\n",
                    srl1_started("20 seconds", "1 time")
                )
            )]
        );
    }

    #[test]
    fn each_unfit_flap_prints_its_line_never_asks_and_sends_nothing() {
        set_credentials();
        let cases = [
            (
                "ethernet-1/1 x",
                5,
                1,
                "\"ethernet-1/1 x\" is not the name of one interface",
            ),
            ("mgmt0", 5, 1, "mgmt0 is the management interface"),
            ("ethernet-1/1", 0, 1, "the delay must be 1 to 300 seconds"),
            ("ethernet-1/1", 301, 1, "the delay must be 1 to 300 seconds"),
            ("ethernet-1/1", 5, 0, "the count must be 1 to 10"),
            ("ethernet-1/1", 5, 11, "the count must be 1 to 10"),
        ];
        for (interface, delay, count, words) in cases {
            let transport = FakeTransport::in_order(Vec::new());

            let flapped = flapped_with(
                &transport,
                "nobs-t-srl1",
                &srl1_flap(interface, delay, count),
            );

            assert_eq!(flapped.err, format!("nobs: flap nobs-t-srl1: {words}\n"));
            assert_eq!(flapped.out, "");
            assert_eq!(flapped.code, 1, "{words}");
            assert!(transport.calls().is_empty(), "{words}");
        }
    }

    #[test]
    fn a_node_with_no_driver_or_a_failed_first_read_prints_the_ssh_line_and_ends_with_1() {
        set_credentials();
        let transport = FakeTransport::in_order(Vec::new());
        let flapped = flapped_with(&transport, "nobs-t-ceos1", &srl1_flap("ethernet-1/1", 5, 1));
        assert_eq!(
            flapped.err,
            "nobs: ssh nobs-t-ceos1: no driver for the kind ceos yet\n"
        );
        assert_eq!(flapped.code, 1);

        let transport = FakeTransport::in_order(vec![Err(device::Error::AuthenticationFailed)]);
        let flapped = flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-1/1", 5, 1));
        assert_eq!(
            flapped.err,
            "nobs: ssh nobs-t-srl1: authentication failed\n"
        );
        assert_eq!(flapped.out, "");
        assert_eq!(flapped.code, 1);
    }

    #[test]
    fn an_interface_disabled_already_is_named_and_ends_with_1_after_one_read() {
        set_credentials();
        let transport = FakeTransport::in_order(vec![Ok(answer(
            0,
            "set / interface ethernet-1/3 admin-state disable\n",
            "",
        ))]);

        let flapped = flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-1/3", 5, 1));

        assert_eq!(
            flapped.err,
            "nobs: flap nobs-t-srl1: ethernet-1/3 is disabled already; nothing sent\n"
        );
        assert_eq!(flapped.out, "");
        assert_eq!(flapped.code, 1);
        assert_eq!(transport.calls().len(), 1);
    }

    #[test]
    fn a_refused_read_or_commit_passes_the_device_words_through_says_as_before_and_ends_with_1() {
        set_credentials();
        let refused = || Ok(answer(1, "nobs-t-answer-out\n", "Error: Commit failed\n"));
        let cases = [vec![refused()], vec![admin_state("enable"), refused()]];
        for answers in cases {
            let calls = answers.len();
            let transport = FakeTransport::in_order(answers);

            let flapped =
                flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-9/99", 5, 1));

            assert_eq!(flapped.out, "nobs-t-answer-out\n");
            assert_eq!(
                flapped.err,
                "Error: Commit failed\nnobs: flap nobs-t-srl1: the device refused the flap; its configuration is as before\n"
            );
            assert_eq!(flapped.code, 1);
            assert_eq!(transport.calls().len(), calls);
        }
    }

    #[test]
    fn a_session_that_broke_after_the_lines_went_says_the_device_takes_it_back_and_ends_with_3() {
        set_credentials();
        let transport =
            FakeTransport::in_order(vec![admin_state("enable"), Err(device::Error::NoAnswer)]);

        let flapped = flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-1/1", 5, 1));

        assert_eq!(flapped.out, "");
        assert_eq!(
            flapped.err,
            "nobs: ssh nobs-t-srl1: no answer in 10 seconds\nnobs: flap nobs-t-srl1: not known whether the device took the flap; it takes it back by itself after 5 seconds\n"
        );
        assert_eq!(flapped.code, 3);
    }

    #[test]
    fn a_failed_read_after_the_delay_or_an_interface_still_disabled_is_not_known_back_and_ends_with_4(
    ) {
        set_credentials();
        let not_back = "nobs: flap nobs-t-srl1: not known whether ethernet-1/1 is back\n";
        let mut still_disabled = vec![admin_state("enable"), committed()];
        still_disabled.extend((0..10).map(|_| admin_state("disable")));
        let cases = [
            (
                vec![
                    admin_state("enable"),
                    committed(),
                    Err(device::Error::NoAnswer),
                ],
                format!("nobs: ssh nobs-t-srl1: no answer in 10 seconds\n{not_back}"),
            ),
            (still_disabled, not_back.to_string()),
        ];
        for (answers, err) in cases {
            let transport = FakeTransport::in_order(answers);

            let flapped = flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-1/1", 5, 1));

            assert_eq!(
                flapped.out,
                format!(
                    "{}nobs-t-srl1  ethernet-1/1 down for 5 seconds\n",
                    srl1_started("5 seconds", "1 time")
                )
            );
            assert_eq!(flapped.err, err);
            assert_eq!(flapped.code, 4);
        }
    }

    #[test]
    fn reads_the_device_refuses_after_the_delay_pass_the_last_refusal_through_and_end_with_4() {
        set_credentials();
        let busy = |n: u32| Ok(answer(1, "", &format!("Error: busy {n}\n")));
        let mut answers = vec![admin_state("enable"), committed()];
        answers.extend((1..=10).map(busy));
        let transport = FakeTransport::in_order(answers);

        let flapped = flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-1/1", 5, 1));

        assert_eq!(
            flapped.out,
            format!(
                "{}nobs-t-srl1  ethernet-1/1 down for 5 seconds\n",
                srl1_started("5 seconds", "1 time")
            )
        );
        assert_eq!(
            flapped.err,
            "Error: busy 10\nnobs: flap nobs-t-srl1: not known whether ethernet-1/1 is back\n"
        );
        assert_eq!(flapped.code, 4);
        assert_eq!(transport.calls().len(), 12);
    }

    #[test]
    fn a_read_the_device_refuses_then_a_read_that_shows_it_back_ends_with_0() {
        set_credentials();
        let transport = FakeTransport::in_order(vec![
            admin_state("enable"),
            committed(),
            Ok(answer(1, "", "Error: busy\n")),
            admin_state("enable"),
        ]);

        let flapped = flapped_with(&transport, "nobs-t-srl1", &srl1_flap("ethernet-1/1", 5, 1));

        assert_eq!(
            flapped.out,
            format!("{}nobs-t-srl1  ethernet-1/1 down for 5 seconds\nnobs-t-srl1  ethernet-1/1 back\n{SRL1_DONE}", srl1_started("5 seconds", "1 time"))
        );
        assert_eq!(flapped.err, "");
        assert_eq!(flapped.code, 0);
    }
}
