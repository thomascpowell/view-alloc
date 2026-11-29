use crate::{collect, model::types::Profile, view};
use anyhow::{anyhow, bail, Context, Result};
use std::{env, process::exit, time::Duration};

const USAGE: &str = "usage: view_alloc [--epoch=<ms>] [--duration=<s>] [--logging=<bool>] [--help] [--skip-tui] --pid=<pid>";

struct Args {
    epoch: u64,
    duration: Option<u64>,
    pid: i32,
    logging: bool,
    skip_tui: bool,
}

fn parse_args() -> Result<Args> {
    let mut epoch: u64 = 50;
    let mut duration: Option<u64> = None;
    let mut pid: Option<i32> = None;
    let mut logging: bool = true;
    let mut skip_tui: bool = false;

    let check_logging = |l: &str| match l {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => bail!("invalid --logging"),
    };

    for arg in env::args().skip(1) {
        if arg == "--help" {
            println!("{}", USAGE);
            exit(0);
        }
        if arg == "--skip-tui" {
            skip_tui = true;
            continue;
        }
        match arg.split_once('=') {
            Some(("--epoch", ms)) => epoch = ms.parse().context("invalid --epoch")?,
            Some(("--duration", s)) => duration = Some(s.parse().context("invalid --duration")?),
            Some(("--pid", p)) => pid = Some(p.parse().context("invalid --pid")?),
            Some(("--logging", l)) => logging = check_logging(l).context("invalid --logging")?,
            _ => bail!("unknown argument {arg}"),
        }
    }

    Ok(Args {
        epoch,
        duration,
        pid: pid.context("no --pid")?,
        logging,
        skip_tui,
    })
}

pub fn run() -> Result<()> {
    let args: Args = parse_args().map_err(|e| anyhow!("{e:#}\n{USAGE}"))?;
    let profile: Profile = collect::run(
        args.pid,
        Duration::from_millis(args.epoch),
        args.duration.map(Duration::from_secs),
        args.logging,
    )?;

    if args.skip_tui {
        println!("\nsummary:\n{profile}");
        Ok(())
    } else {
        view::show(&profile)
    }
}
