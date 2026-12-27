use crate::args::Args;
use crate::error::{Error, Result};
use crate::process;
use std::process::Command;

pub fn run(args: &Args) -> Result<()> {
    let python = args
        .option("python")
        .unwrap_or(if cfg!(windows) { "python" } else { "python3" });
    let mut command = Command::new(python);
    command.arg(process::root().join("xtask/tools/entity_gallery.py"));
    for name in ["bin", "jar", "data-version", "output"] {
        command
            .arg(format!("--{name}"))
            .arg(args.require_option(name)?);
    }
    for name in ["size", "id", "witnesses", "cases", "views"] {
        if args.flag(name) && args.option(name).is_none() {
            return Err(Error::message(format!("missing value for --{name}")));
        }
        if let Some(value) = args.option(name) {
            command.arg(format!("--{name}")).arg(value);
        }
    }
    process::run(&mut command)
}
