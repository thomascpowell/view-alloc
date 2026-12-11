use crate::{collect, model::types::Profile, view};
use anyhow::{Context, Result, anyhow, bail};
use std::{env, process::exit, time::Duration};

const DEFAULT_DURATION: u64 = 30;
const USAGE: &str = "usage: view_alloc [--epoch=<ms>] [--duration=<s>] [--logging=<bool>] [--help] [--skip-tui] --pid=<pid>\n\
                     defaults: --epoch=50, --duration=30, --logging=true";

struct Args {
    epoch: u64,
    duration: Option<u64>,
    pid: i32,
    logging: bool,
    skip_tui: bool,
}

fn parse_args() -> Result<Args> {
    let mut epoch: u64 = 50;
    let mut duration: Option<u64> = Some(DEFAULT_DURATION);
    let mut pid: Option<i32> = None;
    let mut logging: bool = true;
    let mut skip_tui: bool = false;

    for arg in env::args().skip(1) {
        if arg == "--help" {
            println!("{USAGE}");
            exit(0);
        }
        if arg == "--skip-tui" {
            skip_tui = true;
            continue;
        }
        match arg.split_once('=') {
            Some(("--epoch", ms)) => epoch = ms.parse().context("invalid --epoch")?,
            Some(("--duration", s)) => {
                let secs: u64 = s.parse().context("invalid --duration")?;
                duration = (secs > 0).then_some(secs);
            }
            Some(("--pid", p)) => pid = Some(p.parse().context("invalid --pid")?),
            Some(("--logging", l)) => logging = l.parse().context("invalid --logging")?,
            _ => bail!("unknown argument {arg}"),
        }
    }

    if epoch == 0 {
        bail!("--epoch must be > 0");
    }
    let pid = pid.context("no --pid")?;
    if pid <= 0 {
        bail!("--pid must be > 0");
    }

    Ok(Args {
        epoch,
        duration,
        pid,
        logging,
        skip_tui,
    })
}

pub fn run() -> Result<()> {
    let args: Args = parse_args().map_err(|e| anyhow!("{e:#}\n{USAGE}"))?;
    let epoch = Duration::from_millis(args.epoch);
    let duration = args.duration.map(Duration::from_secs);

    if args.skip_tui {
        let profile: Profile = collect::run(args.pid, epoch, duration, args.logging)?;
        println!("\nsummary:\n{profile}");
        Ok(())
    } else {
        let collector = collect::spawn(args.pid, epoch, duration)?;
        view::show(collector)
    }
}
