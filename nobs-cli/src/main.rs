use clap::error::ErrorKind;
use clap::Parser;
use nobs_cli::{run, Cli};
use nobs_core::runner::RealRunner;

fn main() {
    let cli = Cli::try_parse().unwrap_or_else(|error| {
        let old_flag = std::env::args().any(|arg| arg == "--dir" || arg.starts_with("--dir="));
        if error.kind() == ErrorKind::UnknownArgument && old_flag {
            let _ = error.print();
            eprintln!("nobs: --dir is now -e; type nobs -e PATH, or nobs --environment PATH");
            std::process::exit(2);
        }
        error.exit()
    });
    std::process::exit(run(cli, &RealRunner));
}
